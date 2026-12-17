//! Face tracking over a clip: a few samples per second, the faces in each
//! (YuNet through fw-vision, on this PC) and the main face, picked so it
//! does not jump between people. Results are cached in
//! `<project dir>/.framewave/faces/`.

use std::path::Path;
use std::time::UNIX_EPOCH;

use anyhow::{Result, bail};
use fw_core::Clip;
use fw_media::{MediaInfo, VideoReader};
use fw_vision::face::{Face, FaceDetector, Letterbox};
use fw_vision::models;
use serde::{Deserialize, Serialize};

mod main_face;

use main_face::{bridge, lerp, pick_mains, same_shot, smooth};

/// Default samples per second.
pub const RATE: f64 = 4.0;
/// A main face missing for at most this long (seconds) is bridged.
pub const MAX_GAP: f64 = 0.5;

/// What the detector found: `(time, faces)` per sample, in time order.
pub type Detections = Vec<(f64, Vec<Face>)>;

/// The faces at one moment of a clip.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct FaceSample {
    /// Timeline time (seconds).
    pub t: f64,
    /// Every face found, best first (0..1 of the source picture).
    pub faces: Vec<Face>,
    /// The face to aim at: picked, gap-bridged and smoothed. `None` when no
    /// face is there.
    pub main: Option<Face>,
}

/// The faces of one clip over time. Use [`FaceTrack::main_at`] to aim a
/// crop or a zoom at the person in the shot.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct FaceTrack {
    /// Samples in time order.
    pub samples: Vec<FaceSample>,
}

impl FaceTrack {
    /// Builds a track from detections `(timeline time, faces)` in time order:
    /// picks the main face of each sample, bridges gaps of up to
    /// [`MAX_GAP`] and smooths the main face's path.
    pub fn new(found: Detections) -> FaceTrack {
        let mut mains = pick_mains(&found);
        bridge(&found, &mut mains);
        smooth(&mut mains);
        let samples = found
            .into_iter()
            .zip(mains)
            .map(|((t, faces), main)| FaceSample { t, faces, main })
            .collect();
        FaceTrack { samples }
    }

    /// The main face at timeline time `t`: interpolated between two samples
    /// of the same face in one shot, else the nearer of the two (so a cut
    /// switches halfway and never aims between two people); held for half a
    /// sample step next to a sample that has one (also before the first and
    /// after the last sample), else `None`.
    pub fn main_at(&self, t: f64) -> Option<Face> {
        let s = &self.samples;
        let i = s.partition_point(|x| x.t <= t);
        if i > 0 && i < s.len() {
            let (a, b) = (&s[i - 1], &s[i]);
            let k = (t - a.t) / (b.t - a.t);
            return match (a.main, b.main) {
                (Some(fa), Some(fb)) if same_shot(&fa, &fb) => Some(lerp(&fa, &fb, k as f32)),
                (Some(fa), Some(fb)) => Some(if k < 0.5 { fa } else { fb }),
                (Some(fa), None) if k <= 0.5 => Some(fa),
                (None, Some(fb)) if k >= 0.5 => Some(fb),
                _ => None,
            };
        }
        let step = match s.as_slice() {
            [a, b, ..] if i == 0 => b.t - a.t,
            [.., a, b] => b.t - a.t,
            _ => 1.0 / RATE,
        };
        let end = if i == 0 { s.first()? } else { s.last()? };
        end.main.filter(|_| (t - end.t).abs() <= step / 2.0)
    }

    /// Share of samples with a main face, 0..1.
    pub fn found_share(&self) -> f64 {
        if self.samples.is_empty() {
            return 0.0;
        }
        let found = self.samples.iter().filter(|s| s.main.is_some()).count();
        found as f64 / self.samples.len() as f64
    }
}

/// A clip's track and how it was made.
#[derive(Debug, Clone)]
pub struct Tracked {
    pub track: FaceTrack,
    /// Pictures run through the detector now (0 when it came from the cache).
    pub detected: usize,
}

/// Tracks the faces of media clip `c` at `rate` samples per second (paths
/// resolve against `base`, the project folder). Reuses the cache when the
/// source, the clip's range, the rate, the detector size and the model are
/// unchanged. `None` when the clip shows no picture.
pub fn track_clip(
    base: &Path,
    c: &Clip,
    detector: &mut FaceDetector,
    rate: f64,
) -> Result<Option<Tracked>> {
    let Some(src) = &c.src else { return Ok(None) };
    let path = fw_media::resolve(base, src);
    let info = fw_media::probe(&path)?;
    if !info.has_video {
        return Ok(None);
    }
    let key = cache_key(
        &path,
        c,
        rate,
        detector.size(),
        models::spec("face")?.sha256,
    )?;
    let file = base
        .join(".framewave")
        .join("faces")
        .join(format!("{key}.json"));
    let cached = std::fs::read(&file)
        .ok()
        .and_then(|b| serde_json::from_slice::<Detections>(&b).ok());
    let (found, detected) = match cached {
        Some(found) => (found, 0),
        None => {
            let (found, detected) = detect_clip(&path, &info, c, detector, rate)?;
            write_cache(&file, &found);
            (found, detected)
        }
    };
    let found = found
        .into_iter()
        .map(|(local, f)| (c.start + local, f))
        .collect();
    Ok(Some(Tracked {
        track: FaceTrack::new(found),
        detected,
    }))
}

/// Name of a clip's cache file: a hash over everything its detections depend
/// on. Moving the clip on the timeline keeps it (times are stored clip-local).
pub fn cache_key(
    path: &Path,
    c: &Clip,
    rate: f64,
    size: (u32, u32),
    model_sha256: &str,
) -> Result<String> {
    let meta = std::fs::metadata(path)?;
    let mtime = meta
        .modified()
        .ok()
        .and_then(|m| m.duration_since(UNIX_EPOCH).ok())
        .map_or(0, |d| d.as_nanos());
    let text = format!(
        "faces 1\n{}\n{}\n{mtime}\n{}\n{}\n{}\n{rate}\n{}x{}\n{model_sha256}",
        path.display(),
        meta.len(),
        c.in_point,
        c.duration,
        serde_json::to_string(&c.speed)?,
        size.0,
        size.1,
    );
    Ok(models::sha256_hex(text.as_bytes())[..32].to_string())
}

/// Clip-local sample times: `rate` per second, the last just inside the clip.
pub(crate) fn sample_times(duration: f64, rate: f64) -> Vec<f64> {
    let steps = ((duration * rate).ceil() as usize).max(1);
    (0..steps)
        .map(|k| (k as f64 / rate).min(duration - 0.01).max(0.0))
        .collect()
}

/// Detections `(clip-local time, faces)` and the number of detector runs.
fn detect_clip(
    path: &Path,
    info: &MediaInfo,
    c: &Clip,
    detector: &mut FaceDetector,
    rate: f64,
) -> Result<(Detections, usize)> {
    let (dw, dh) = detector.size();
    let fit = Letterbox::new(info.width, info.height, dw, dh);
    let times = sample_times(c.duration, rate);
    if info.still {
        let f = fw_media::decode_image(path, fit.content_w, fit.content_h, 0.0)?;
        let faces = detector.detect(&f.data, f.width, f.height)?;
        return Ok((times.into_iter().map(|t| (t, faces.clone())).collect(), 1));
    }
    let mut reader = VideoReader::new(path, fit.content_w, fit.content_h, info.fps, info.duration);
    let mut rgba = Vec::new();
    let mut found = Vec::with_capacity(times.len());
    for local in times {
        let f = reader.frame_at(c.source_time(c.start + local))?;
        i420_to_rgba(&f.data, f.width as usize, f.height as usize, &mut rgba)?;
        found.push((local, detector.detect(&rgba, f.width, f.height)?));
    }
    let n = found.len();
    Ok((found, n))
}

/// Best effort: a project folder that cannot be written only loses the cache.
fn write_cache(file: &Path, found: &[(f64, Vec<Face>)]) {
    if let (Some(dir), Ok(json)) = (file.parent(), serde_json::to_vec(found)) {
        let _ = std::fs::create_dir_all(dir).and_then(|_| std::fs::write(file, json));
    }
}

/// BT.709 limited-range I420 (what `VideoReader` delivers) to RGBA.
fn i420_to_rgba(data: &[u8], w: usize, h: usize, out: &mut Vec<u8>) -> Result<()> {
    let (cw, ch) = (w.div_ceil(2), h.div_ceil(2));
    if data.len() < w * h + 2 * cw * ch {
        bail!(
            "video frame is {} bytes, too short for {w}x{h} I420",
            data.len()
        );
    }
    let (luma, chroma) = data.split_at(w * h);
    let (us, vs) = chroma.split_at(cw * ch);
    out.clear();
    out.reserve(w * h * 4);
    let px = |v: f32| v.round().clamp(0.0, 255.0) as u8;
    for y in 0..h {
        for x in 0..w {
            let l = 1.164 * (luma[y * w + x] as f32 - 16.0);
            let u = us[(y / 2) * cw + x / 2] as f32 - 128.0;
            let v = vs[(y / 2) * cw + x / 2] as f32 - 128.0;
            out.extend_from_slice(&[
                px(l + 1.793 * v),
                px(l - 0.213 * u - 0.533 * v),
                px(l + 2.112 * u),
                255,
            ]);
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn cache_key_follows_what_detections_depend_on() {
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join("a.mp4");
        std::fs::write(&file, b"video").unwrap();
        let clip = Clip::media("a.mp4", 0.0, 4.0);
        let key = |c: &Clip, rate: f64, size: (u32, u32), sha: &str| {
            cache_key(&file, c, rate, size, sha).unwrap()
        };
        let base = key(&clip, 4.0, (640, 384), "aa");
        assert_eq!(base.len(), 32);
        let mut moved = clip.clone();
        moved.start = 12.0;
        assert_eq!(
            key(&moved, 4.0, (640, 384), "aa"),
            base,
            "moving a clip keeps the cache"
        );
        let mut later = clip.clone();
        later.in_point = 1.0;
        let mut shorter = clip.clone();
        shorter.duration = 3.0;
        let mut faster = clip.clone();
        faster.speed = fw_core::Anim::Const(2.0);
        for other in [
            key(&clip, 2.0, (640, 384), "aa"),
            key(&later, 4.0, (640, 384), "aa"),
            key(&shorter, 4.0, (640, 384), "aa"),
            key(&faster, 4.0, (640, 384), "aa"),
            key(&clip, 4.0, (320, 192), "aa"),
            key(&clip, 4.0, (640, 384), "bb"),
        ] {
            assert_ne!(other, base);
        }
        std::fs::write(&file, b"other video").unwrap();
        assert_ne!(key(&clip, 4.0, (640, 384), "aa"), base, "a changed file");
    }

    #[test]
    fn i420_becomes_rgba() {
        // 2x2 picture: luma 16 (black) and 235 (white), neutral chroma.
        let data = [16, 235, 235, 16, 128, 128];
        let mut out = Vec::new();
        i420_to_rgba(&data, 2, 2, &mut out).unwrap();
        assert_eq!(&out[..8], &[0, 0, 0, 255, 255, 255, 255, 255]);
        // Pure red in BT.709 limited range: Y 63, U 102, V 240.
        i420_to_rgba(&[63, 63, 63, 63, 102, 240], 2, 2, &mut out).unwrap();
        assert!(out[0] > 250 && out[1] < 5 && out[2] < 5, "{:?}", &out[..4]);
        assert!(i420_to_rgba(&data[..5], 2, 2, &mut out).is_err());
        assert_eq!(sample_times(1.0, 4.0), vec![0.0, 0.25, 0.5, 0.75]);
        assert_eq!(sample_times(0.0, 4.0), vec![0.0]);
    }
}
