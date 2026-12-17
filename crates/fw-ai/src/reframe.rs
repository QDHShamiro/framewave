//! Auto reframe: turns a landscape edit into 9:16 (or any size) and keeps
//! the interesting part of each shot in view.
//!
//! Interest = motion between frames + detail (edges), summed per column.
//! The crop window goes where that sum is highest, then the path is smoothed
//! so the virtual camera moves calmly and only when it has to.
//!
//! Faces (see [`Faces`]): where a shot has a main face, the window aims at
//! it instead and keeps the whole face, with room beside and above it, in
//! the crop. A picture taller than the crop then also pans up and down to
//! its faces (a clip without one keeps its own `transform.y`).

use std::path::Path;

use anyhow::Result;
use fw_core::{Anim, Clip, ClipKind, Ease, Fit, Key, Op, Project, TrackKind};
use fw_media::{MediaInfo, VideoReader};
use fw_vision::face::{DEFAULT_SIZE, Face, FaceDetector};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

use crate::faces;

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
pub struct ReframeOptions {
    #[serde(default = "width")]
    pub width: u32,
    #[serde(default = "height")]
    pub height: u32,
    /// Analysis samples per second.
    #[serde(default = "rate")]
    pub samples_per_second: f64,
    /// Ignore focus moves smaller than this share of the frame width.
    #[serde(default = "dead_zone")]
    pub dead_zone: f64,
    /// Aim at faces: `auto` (default), `on` or `off`.
    #[serde(default)]
    pub faces: Faces,
}

fn width() -> u32 {
    1080
}
fn height() -> u32 {
    1920
}
fn rate() -> f64 {
    3.0
}
fn dead_zone() -> f64 {
    0.07
}

impl Default for ReframeOptions {
    fn default() -> Self {
        ReframeOptions {
            width: width(),
            height: height(),
            samples_per_second: rate(),
            dead_zone: dead_zone(),
            faces: Faces::Auto,
        }
    }
}

/// Whether reframe aims at faces.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "lowercase")]
pub enum Faces {
    /// Aim at faces when the face model is installed (`framewave setup face`).
    #[default]
    Auto,
    /// Aim at faces; fail when the face model is missing.
    On,
    /// Motion and detail only.
    Off,
}

/// Reframe ops and what faces did.
#[derive(Debug, Clone)]
pub struct Plan {
    pub ops: Vec<Op>,
    pub faces: FaceReport,
}

/// How reframe used faces.
#[derive(Debug, Clone, Default, Serialize)]
pub struct FaceReport {
    /// The face model ran.
    pub used: bool,
    /// Why it did not, under `auto`.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub note: Option<String>,
    /// Panned clips and the share of their samples with a face.
    pub clips: Vec<ClipFaces>,
}

#[derive(Debug, Clone, Serialize)]
pub struct ClipFaces {
    pub clip: String,
    pub found_share: f64,
}

const AW: u32 = 160;
/// Room kept beside a face, as a share of its width.
const SIDE_ROOM: f64 = 0.25;
/// Room kept above a face (hair, headroom), as a share of its height.
const HEADROOM: f64 = 0.5;
/// Room kept below a face (chin), as a share of its height.
const CHIN_ROOM: f64 = 0.2;
/// Where a face centre sits in a crop that is shorter than the picture
/// (share of the crop height from the top).
const FACE_LINE: f64 = 0.4;

/// Column interest of a grey frame, mixed with motion against `prev`.
fn columns(y: &[u8], prev: Option<&[u8]>, w: usize, h: usize) -> Vec<f64> {
    let mut col = vec![0f64; w];
    for r in 1..h - 1 {
        for (c, slot) in col.iter_mut().enumerate().take(w - 1).skip(1) {
            let i = r * w + c;
            let gx = (y[i + 1] as f64 - y[i - 1] as f64).abs();
            let gy = (y[i + w] as f64 - y[i - w] as f64).abs();
            let m = prev
                .map(|p| (y[i] as f64 - p[i] as f64).abs())
                .unwrap_or(0.0);
            *slot += 0.3 * (gx + gy) + 2.0 * m;
        }
    }
    col
}

/// Centre (0..1) of the window of width `frac` with the most interest.
fn best_center(col: &[f64], frac: f64) -> f64 {
    let w = col.len();
    let win = ((w as f64 * frac).round() as usize).clamp(1, w);
    let mut sum: f64 = col[..win].iter().sum();
    let mut best = (sum, 0usize);
    for s in 1..=w - win {
        sum += col[s + win - 1] - col[s - 1];
        if sum > best.0 * 1.0001 {
            best = (sum, s);
        }
    }
    let total: f64 = col.iter().sum();
    if total <= 1e-9 {
        return 0.5;
    }
    (best.1 as f64 + win as f64 / 2.0) / w as f64
}

/// Smooths raw focus points into a calm camera path (median, dead zone).
pub fn smooth_path(raw: &[f64], dead: f64) -> Vec<f64> {
    let n = raw.len();
    let med: Vec<f64> = (0..n)
        .map(|i| {
            let mut w: Vec<f64> = raw[i.saturating_sub(2)..(i + 3).min(n)].to_vec();
            w.sort_by(f64::total_cmp);
            w[w.len() / 2]
        })
        .collect();
    let mut out = Vec::with_capacity(n);
    let mut cur = med.first().copied().unwrap_or(0.5);
    for m in med {
        if (m - cur).abs() > dead {
            cur = m;
        }
        out.push(cur);
    }
    out
}

/// Focus path of one clip: (clip-local time, centre 0..1).
fn analyze_clip(base: &Path, c: &Clip, frac: f64, sps: f64) -> Result<Vec<(f64, f64)>> {
    let Some(src) = &c.src else { return Ok(vec![]) };
    let path = fw_media::resolve(base, src);
    let info = fw_media::probe(&path)?;
    if !info.has_video || info.still {
        return Ok(vec![]);
    }
    let ah = (((AW as f64 * info.height as f64 / info.width.max(1) as f64) as u32).max(2) + 1) & !1;
    let mut reader = VideoReader::new(&path, AW, ah, info.fps, info.duration);
    let (w, h) = (AW as usize, ah as usize);
    let steps = ((c.duration * sps).ceil() as usize).max(1);
    let mut prev: Option<Vec<u8>> = None;
    let mut out = Vec::with_capacity(steps);
    for k in 0..steps {
        let local = (k as f64 / sps).min(c.duration - 0.01).max(0.0);
        let f = reader.frame_at(c.source_time(c.start + local))?;
        let y = &f.data[..w * h];
        let col = columns(y, prev.as_deref(), w, h);
        out.push((local, best_center(&col, frac)));
        prev = Some(y.to_vec());
    }
    Ok(out)
}

/// One pan direction of the crop window.
#[derive(Debug, Clone, Copy)]
enum Axis {
    X,
    Y,
}

impl Axis {
    /// Window centre that frames face `f` when the window is `frac` of the
    /// picture: across, on the eyes, nose and mouth (a face turned aside
    /// gets room on the side it looks to); up and down, a little below the
    /// face so it sits at [`FACE_LINE`].
    fn aim(self, f: &Face, frac: f64) -> f64 {
        match self {
            Axis::X => f.landmarks.iter().map(|p| p[0] as f64).sum::<f64>() / 5.0,
            Axis::Y => f.center().1 as f64 + (0.5 - FACE_LINE) * frac,
        }
    }

    /// The face plus the room it needs on this axis (0..1 of the picture).
    fn room(self, f: &Face) -> (f64, f64) {
        let (x, y, w, h) = (f.x as f64, f.y as f64, f.w as f64, f.h as f64);
        match self {
            Axis::X => (x - SIDE_ROOM * w, x + w + SIDE_ROOM * w),
            Axis::Y => (y - HEADROOM * h, y + h + CHIN_ROOM * h),
        }
    }
}

/// Window centres (0..1 of the picture) along one axis, the window being
/// `frac` of the picture. Samples with a main face aim at it, the others
/// keep `fallback`; the path is smoothed like the plain one, then every
/// face is kept inside with its room (a face too big for that fills the
/// window). Without faces this is exactly `smooth_path(fallback, dead)`.
fn follow(fallback: &[f64], mains: &[Option<Face>], axis: Axis, frac: f64, dead: f64) -> Vec<f64> {
    let raw: Vec<f64> = fallback
        .iter()
        .zip(mains)
        .map(|(&v, m)| m.map_or(v, |f| axis.aim(&f, frac)))
        .collect();
    let mut out = smooth_path(&raw, dead);
    let half = frac / 2.0;
    for (c, m) in out.iter_mut().zip(mains) {
        if let Some(f) = m {
            // The window holds the face and its room, or stays inside them
            // when they are bigger than the window.
            let (lo, hi) = axis.room(f);
            let (a, b) = (hi - half, lo + half);
            *c = c.clamp(a.min(b), a.max(b));
        }
    }
    out
}

/// `transform.x` or `.y` pixel offsets that put window centres in the middle
/// of a `canvas` pixels long frame, for a picture shown `disp` pixels long,
/// never past the picture edge.
fn offsets(centers: &[f64], disp: f64, canvas: f64) -> Vec<f64> {
    let limit = (disp - canvas) / 2.0;
    centers
        .iter()
        .map(|c| ((0.5 - c) * disp).clamp(-limit, limit).round())
        .collect()
}

/// Camera keys through `offsets` at clip-local `times`.
fn pan(times: &[f64], offsets: &[f64]) -> Anim {
    let mut keys: Vec<Key> = Vec::new();
    for (&t, &x) in times.iter().zip(offsets) {
        if keys.last().is_none_or(|k| k.v != x) {
            // Hold, then glide to the new spot in 0.5 s.
            if let Some(last) = keys.last().cloned() {
                let glide = (t - 0.5).max(last.t + 0.01);
                keys.push(Key {
                    t: crate::round(glide),
                    v: last.v,
                    ease: Ease::InOut,
                });
            }
            keys.push(Key {
                t: crate::round(t),
                v: x,
                ease: Ease::Linear,
            });
        }
    }
    match keys.as_slice() {
        [] => Anim::Const(0.0),
        [one] => Anim::Const(one.v),
        _ => Anim::Keys(keys),
    }
}

/// The face detector for `mode`, or why there is none under `auto`.
fn detector(mode: Faces, installed: bool) -> Result<(Option<FaceDetector>, Option<String>)> {
    let new = || FaceDetector::new(DEFAULT_SIZE.0, DEFAULT_SIZE.1);
    Ok(match mode {
        Faces::Off => (None, None),
        Faces::Auto if !installed => (
            None,
            Some("face model not installed: run `framewave setup face` to aim at faces".into()),
        ),
        Faces::Auto => match new() {
            Ok(d) => (Some(d), None),
            Err(e) => (None, Some(format!("faces skipped: {e:#}"))),
        },
        Faces::On => (Some(new()?), None),
    })
}

/// Ops that switch the canvas to the new size and pan every clip so its
/// subject stays in frame.
pub fn reframe(project: &Project, base: &Path, o: &ReframeOptions) -> Result<Vec<Op>> {
    Ok(plan(project, base, o)?.ops)
}

/// [`reframe`] with a report on faces.
pub fn plan(project: &Project, base: &Path, o: &ReframeOptions) -> Result<Plan> {
    let (mut detector, note) = detector(o.faces, fw_vision::models::is_present("face"))?;
    let mut plan = plan_with(project, base, o, detector.as_mut())?;
    plan.faces.note = note;
    Ok(plan)
}

fn plan_with(
    project: &Project,
    base: &Path,
    o: &ReframeOptions,
    mut detector: Option<&mut FaceDetector>,
) -> Result<Plan> {
    let mut ops = vec![Op::SetSettings {
        width: Some(o.width),
        height: Some(o.height),
        fps: None,
        background: None,
        motion_blur: None,
        shutter_angle: None,
        blur_samples: None,
        loudness: None,
        true_peak: None,
    }];
    let mut report = FaceReport {
        used: detector.is_some(),
        ..FaceReport::default()
    };
    for t in project.tracks.iter().filter(|t| t.kind == TrackKind::Video) {
        for c in t.clips.iter().filter(|c| c.kind() == ClipKind::Media) {
            let Some(src) = &c.src else { continue };
            let Ok(info) = fw_media::probe(&fw_media::resolve(base, src)) else {
                continue;
            };
            if info.has_video {
                let (more, faces) = clip_ops(base, c, &info, o, detector.as_deref_mut())?;
                ops.extend(more);
                report.clips.extend(faces);
            }
        }
    }
    Ok(Plan { ops, faces: report })
}

/// Ops of one clip: cover the canvas, then pan to the subject. With a
/// detector, also the clip's share of samples with a face.
fn clip_ops(
    base: &Path,
    c: &Clip,
    info: &MediaInfo,
    o: &ReframeOptions,
    detector: Option<&mut FaceDetector>,
) -> Result<(Vec<Op>, Option<ClipFaces>)> {
    let (cw, ch) = (o.width as f64, o.height as f64);
    let (sw, sh) = (info.width.max(1) as f64, info.height.max(1) as f64);
    let k = (cw / sw).max(ch / sh);
    let (disp_w, disp_h) = (sw * k, sh * k);
    let frac = (cw / disp_w).min(1.0);
    let frac_y = (ch / disp_h).min(1.0);
    let set = |path: &str, value| Op::Set {
        clip: c.id.clone(),
        path: path.into(),
        value,
    };
    let mut ops = vec![set("transform.fit", serde_json::json!(Fit::Cover))];
    let pan_y = frac_y <= 0.98 && detector.is_some();
    if frac > 0.98 && !pan_y {
        return Ok((ops, None));
    }
    let mut raw = if frac <= 0.98 {
        analyze_clip(base, c, frac, o.samples_per_second)?
    } else {
        Vec::new()
    };
    let mut mains = vec![None; raw.len()];
    let mut seen = None;
    if let Some(d) = detector
        && let Some(found) = faces::track_clip(base, c, d, faces::RATE)?
    {
        if raw.is_empty() {
            // Stills, and pictures that only pan up and down.
            raw = faces::sample_times(c.duration, o.samples_per_second)
                .into_iter()
                .map(|t| (t, 0.5))
                .collect();
        }
        mains = raw
            .iter()
            .map(|(t, _)| found.track.main_at(c.start + t))
            .collect();
        seen = Some(ClipFaces {
            clip: c.id.clone(),
            found_share: crate::round(found.track.found_share()),
        });
    }
    let times: Vec<f64> = raw.iter().map(|p| p.0).collect();
    if frac <= 0.98 {
        let cols: Vec<f64> = raw.iter().map(|p| p.1).collect();
        let xs = follow(&cols, &mains, Axis::X, frac, o.dead_zone);
        let keys = pan(&times, &offsets(&xs, disp_w, cw));
        ops.push(set("transform.x", serde_json::to_value(keys)?));
    }
    // Without a face to aim at, the clip keeps its own `transform.y`.
    if pan_y && mains.iter().any(Option::is_some) {
        let ys = follow(&vec![0.5; raw.len()], &mains, Axis::Y, frac_y, o.dead_zone);
        let keys = pan(&times, &offsets(&ys, disp_h, ch));
        ops.push(set("transform.y", serde_json::to_value(keys)?));
    }
    Ok((ops, seen))
}

#[cfg(test)]
mod tests {
    use super::*;
    use fw_core::Editor;

    #[test]
    fn window_follows_detail() {
        let mut col = vec![1.0; 100];
        for v in &mut col[10..20] {
            *v = 50.0;
        }
        let c = best_center(&col, 0.3);
        assert!(c > 0.1 && c < 0.25, "{c}");
        assert_eq!(best_center(&[0.0; 50], 0.3), 0.5);
    }

    #[test]
    fn path_ignores_jitter() {
        let raw = [0.5, 0.52, 0.48, 0.51, 0.2, 0.21, 0.2, 0.19, 0.2];
        let s = smooth_path(&raw, 0.07);
        assert_eq!(s[0], 0.5);
        assert_eq!(s[2], 0.5);
        assert!((s[8] - 0.2).abs() < 0.02);
    }

    fn face(x: f32, y: f32, w: f32, h: f32) -> Face {
        Face {
            x,
            y,
            w,
            h,
            score: 0.9,
            landmarks: [[x + w / 2.0, y + h / 2.0]; 5],
        }
    }

    #[test]
    fn window_aims_at_faces_and_keeps_them_whole() {
        let cols = [0.3; 6];
        // No faces: the plain smoothed path.
        let none = vec![None; 6];
        assert_eq!(
            follow(&cols, &none, Axis::X, 0.3, 0.07),
            smooth_path(&cols, 0.07)
        );
        // A face on the right for the second half: the window goes there.
        let f = face(0.65, 0.3, 0.1, 0.2);
        let mains = [None, None, None, Some(f), Some(f), Some(f)];
        let xs = follow(&cols, &mains, Axis::X, 0.3, 0.07);
        assert_eq!(&xs[..3], &[0.3; 3]);
        assert!(xs[3..].iter().all(|x| (x - 0.7).abs() < 1e-6), "{xs:?}");
        // One sample with a face, smoothed away: still nudged so the face
        // and its room (0.625..0.775) fit in the window (0.3 wide).
        let mains = [None, None, Some(f), None, None, None];
        let xs = follow(&cols, &mains, Axis::X, 0.3, 0.07);
        assert!((xs[2] - 0.625).abs() < 1e-6 && xs[1] == 0.3, "{xs:?}");
        // A face bigger than the window fills it: aimed at the eyes, nose
        // and mouth, never past the face and its room (0.1..0.7).
        let big = face(0.2, 0.1, 0.4, 0.6);
        let xs = follow(&cols, &[Some(big); 6], Axis::X, 0.3, 0.07);
        assert!(xs.iter().all(|x| (x - 0.4).abs() < 1e-6), "{xs:?}");
        for (features, window) in [(0.5, 0.5), (0.66, 0.55)] {
            let turned = Face {
                landmarks: [[features, 0.4]; 5],
                ..big
            };
            let xs = follow(&cols, &[Some(turned); 6], Axis::X, 0.3, 0.07);
            assert!(xs.iter().all(|x| (x - window).abs() < 1e-6), "{xs:?}");
        }
        // Up and down: the face sits a little above the middle, with
        // headroom above it inside the crop.
        let top = face(0.4, 0.15, 0.2, 0.2);
        let ys = follow(&[0.5; 4], &[Some(top); 4], Axis::Y, 0.5, 0.07);
        let window = (ys[0] - 0.25, ys[0] + 0.25);
        assert!((ys[0] - 0.3).abs() < 1e-6, "{ys:?}");
        assert!(
            window.0 <= 0.15 - 0.1 && window.1 >= 0.35 + 0.04,
            "{window:?}"
        );
    }

    #[test]
    fn faces_off_and_auto_without_model_make_no_detector() {
        let (d, note) = detector(Faces::Off, true).unwrap();
        assert!(d.is_none() && note.is_none());
        let (d, note) = detector(Faces::Auto, false).unwrap();
        assert!(d.is_none() && note.unwrap().contains("framewave setup face"));
        let o: ReframeOptions = serde_json::from_str("{}").unwrap();
        assert_eq!(o.faces, Faces::Auto);
        let o: ReframeOptions = serde_json::from_str(r#"{"faces":"off"}"#).unwrap();
        assert_eq!(o.faces, Faces::Off);
    }

    /// `reframe` as it was before faces, word for word.
    fn reframe_before_faces(project: &Project, base: &Path, o: &ReframeOptions) -> Result<Vec<Op>> {
        let (cw, ch) = (o.width as f64, o.height as f64);
        let mut ops = vec![Op::SetSettings {
            width: Some(o.width),
            height: Some(o.height),
            fps: None,
            background: None,
            motion_blur: None,
            shutter_angle: None,
            blur_samples: None,
            loudness: None,
            true_peak: None,
        }];
        for t in project.tracks.iter().filter(|t| t.kind == TrackKind::Video) {
            for c in t.clips.iter().filter(|c| c.kind() == ClipKind::Media) {
                let Some(src) = &c.src else { continue };
                let Ok(info) = fw_media::probe(&fw_media::resolve(base, src)) else {
                    continue;
                };
                if !info.has_video {
                    continue;
                }
                let (sw, sh) = (info.width.max(1) as f64, info.height.max(1) as f64);
                let k = (cw / sw).max(ch / sh);
                let disp_w = sw * k;
                let frac = (cw / disp_w).min(1.0);
                ops.push(Op::Set {
                    clip: c.id.clone(),
                    path: "transform.fit".into(),
                    value: serde_json::json!(Fit::Cover),
                });
                if frac > 0.98 {
                    continue;
                }
                let raw = analyze_clip(base, c, frac, o.samples_per_second)?;
                let centers: Vec<f64> =
                    smooth_path(&raw.iter().map(|p| p.1).collect::<Vec<_>>(), o.dead_zone);
                let limit = (disp_w - cw) / 2.0;
                let to_x = |cx: f64| ((0.5 - cx) * disp_w).clamp(-limit, limit).round();
                let mut keys: Vec<Key> = Vec::new();
                for (i, (t, _)) in raw.iter().enumerate() {
                    let x = to_x(centers[i]);
                    if keys.last().is_none_or(|k| k.v != x) {
                        // Hold, then glide to the new spot in 0.5 s.
                        if let Some(last) = keys.last().cloned() {
                            let glide = (t - 0.5).max(last.t + 0.01);
                            keys.push(Key {
                                t: crate::round(glide),
                                v: last.v,
                                ease: Ease::InOut,
                            });
                        }
                        keys.push(Key {
                            t: crate::round(*t),
                            v: x,
                            ease: Ease::Linear,
                        });
                    }
                }
                let value = match keys.as_slice() {
                    [] => Anim::Const(0.0),
                    [one] => Anim::Const(one.v),
                    _ => Anim::Keys(keys),
                };
                ops.push(Op::Set {
                    clip: c.id.clone(),
                    path: "transform.x".into(),
                    value: serde_json::to_value(value)?,
                });
            }
        }
        Ok(ops)
    }

    /// A box moving across a wide video, a wide still and a tall video, made
    /// by ffmpeg in `dir`, as one project. `None` without ffmpeg.
    fn three_shots(dir: &Path) -> Option<Project> {
        let ffmpeg = |args: &str, out: &str| {
            fw_media::proc::ffmpeg()
                .args(["-y", "-loglevel", "error"])
                .args(args.split(' '))
                .arg(dir.join(out))
                .status()
                .is_ok_and(|s| s.success())
        };
        let x264 = "-c:v libx264 -pix_fmt yuv420p";
        let made = ffmpeg(
            &format!(
                "-f lavfi -i color=c=black:s=640x360:r=25:d=3 -f lavfi -i testsrc2=s=120x120:r=25:d=3 -filter_complex [0][1]overlay=x='40+150*t':y=120 {x264}"
            ),
            "moving.mp4",
        ) && ffmpeg("-f lavfi -i testsrc2=s=640x360 -frames:v 1", "still.png")
            && ffmpeg(
                &format!("-f lavfi -i testsrc2=s=180x320:r=25:d=1 {x264}"),
                "tall.mp4",
            );
        if !made {
            return None;
        }
        let mut ed = Editor::new(Project::with_size(1920, 1080, 25.0));
        let add = |src: &str, start: f64, len: f64| Op::AddClip {
            track: "v1".into(),
            clip: Clip::media(src, start, len),
        };
        ed.edit(&[
            add("moving.mp4", 0.0, 3.0),
            add("still.png", 3.0, 1.0),
            add("tall.mp4", 4.0, 1.0),
        ])
        .unwrap();
        Some(ed.into_project())
    }

    #[test]
    fn without_faces_the_ops_are_unchanged() {
        let dir = tempfile::tempdir().unwrap();
        let Some(p) = three_shots(dir.path()) else {
            eprintln!("skipped: no ffmpeg with libx264");
            return;
        };
        for (width, height) in [(1080, 1920), (1080, 1080), (1920, 1080)] {
            let mut o = ReframeOptions {
                width,
                height,
                faces: Faces::Off,
                ..ReframeOptions::default()
            };
            let before = reframe_before_faces(&p, dir.path(), &o).unwrap();
            assert_eq!(
                reframe(&p, dir.path(), &o).unwrap(),
                before,
                "{width}x{height}"
            );
            // `auto` without the model plans with no detector: the same ops.
            o.faces = Faces::Auto;
            let plan = plan_with(&p, dir.path(), &o, None).unwrap();
            assert_eq!(plan.ops, before, "{width}x{height}");
            assert!(!plan.faces.used && plan.faces.clips.is_empty());
        }
        // Not a trivial case: the moving box makes a pan with several keys.
        let o = ReframeOptions {
            faces: Faces::Off,
            ..ReframeOptions::default()
        };
        let ops = reframe(&p, dir.path(), &o).unwrap();
        let keyed = ops.iter().any(|op| {
            matches!(op, Op::Set { path, value, .. }
                if path == "transform.x" && value.as_array().is_some_and(|k| k.len() > 2))
        });
        assert!(keyed, "{ops:?}");
        assert!(!dir.path().join(".framewave").exists(), "no face cache");
    }

    #[test]
    fn a_clip_without_faces_keeps_its_own_y() {
        if !fw_vision::models::is_present("face") {
            eprintln!("skipped: face model not installed (run `framewave setup face`)");
            return;
        }
        let dir = tempfile::tempdir().unwrap();
        let Some(mut p) = three_shots(dir.path()) else {
            eprintln!("skipped: no ffmpeg with libx264");
            return;
        };
        // On a wide canvas the tall test picture would pan up and down to a
        // face, but it shows none.
        let tall = p.tracks[0]
            .clips
            .iter_mut()
            .find(|c| c.src.as_deref() == Some("tall.mp4"))
            .unwrap();
        tall.transform.y = Anim::Const(100.0);
        let id = tall.id.clone();
        let o = ReframeOptions {
            width: 1920,
            height: 1080,
            faces: Faces::On,
            ..ReframeOptions::default()
        };
        let plan = plan(&p, dir.path(), &o).unwrap();
        assert!(plan.faces.used, "{:?}", plan.faces);
        assert!(
            plan.faces
                .clips
                .iter()
                .any(|c| c.clip == id && c.found_share == 0.0),
            "{:?}",
            plan.faces
        );
        let y = plan
            .ops
            .iter()
            .any(|op| matches!(op, Op::Set { path, .. } if path == "transform.y"));
        assert!(!y, "{:?}", plan.ops);
    }
}
