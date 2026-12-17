//! Auto reframe: turns a landscape edit into 9:16 (or any size) and keeps
//! the interesting part of each shot in view.
//!
//! Interest = motion between frames + detail (edges), summed per column.
//! The crop window goes where that sum is highest, then the path is smoothed
//! so the virtual camera moves calmly and only when it has to.

use std::path::Path;

use anyhow::Result;
use fw_core::{Anim, Clip, ClipKind, Ease, Fit, Key, Op, Project, TrackKind};
use fw_media::VideoReader;
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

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
        }
    }
}

const AW: u32 = 160;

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

/// Ops that switch the canvas to the new size and pan every landscape
/// clip so its subject stays in frame.
pub fn reframe(project: &Project, base: &Path, o: &ReframeOptions) -> Result<Vec<Op>> {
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

#[cfg(test)]
mod tests {
    use super::*;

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
}
