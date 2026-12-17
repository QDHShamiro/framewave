//! `punch` and `shake`: camera hits on a clip at timeline times. They key
//! the clip's transform, so motion blur blurs them and `undo` takes them
//! back.

use std::path::PathBuf;

use anyhow::{Result, bail};
use clap::Args;
use fw_core::{Clip, Op, TrackKind};
use schemars::JsonSchema;
use serde::Deserialize;
use serde_json::{Value, json};

use crate::edit::run_ops;
use crate::store::Doc;

/// Zoom punch on a clip at timeline times: the zoom jumps in by `amount`
/// (0.1 = 10%) and eases back over `len` seconds. `point` X,Y zooms into
/// that spot instead of the anchor. The clip's own scale keys stay and the
/// punch multiplies into them.
#[derive(Debug, Args, Deserialize, JsonSchema)]
pub struct PunchArgs {
    /// Project file (`*.fw.json`).
    pub project: PathBuf,
    /// Clip id.
    pub clip: String,
    /// Timeline seconds of the punches, e.g. 1.5,3,4.5.
    #[arg(long, value_delimiter = ',', required = true)]
    pub at: Vec<f64>,
    /// Zoom added at the peak: 0.1 = 10%.
    #[arg(long, default_value_t = 0.1)]
    #[serde(default = "punch_amount")]
    pub amount: f64,
    /// Zoom into this point, X,Y from 0 to 1 (0,0 = top left, 0.5,0.5 = centre).
    #[arg(long, value_delimiter = ',')]
    #[serde(default)]
    pub point: Option<Vec<f64>>,
    /// Seconds the zoom takes to ease back.
    #[arg(long, default_value_t = 0.3)]
    #[serde(default = "punch_len")]
    pub len: f64,
}

/// Camera shake hit on a clip at timeline times: the shake jumps to
/// `amount` (a fraction of the canvas width; 0.015 is a clean hit, 0.03 is
/// wild) and settles over `len` seconds. Full-frame clips zoom in a little
/// while they shake so no edge shows, and motion blur blurs the shake.
#[derive(Debug, Args, Deserialize, JsonSchema)]
pub struct ShakeArgs {
    /// Project file (`*.fw.json`).
    pub project: PathBuf,
    /// Clip id.
    pub clip: String,
    /// Timeline seconds of the hits, e.g. 2,6.
    #[arg(long, value_delimiter = ',', required = true)]
    pub at: Vec<f64>,
    /// Peak shake as a fraction of the canvas width.
    #[arg(long, default_value_t = 0.015)]
    #[serde(default = "shake_amount")]
    pub amount: f64,
    /// Seconds the shake takes to settle.
    #[arg(long, default_value_t = 0.35)]
    #[serde(default = "shake_len")]
    pub len: f64,
    /// Wobbles per second for this clip (default 12).
    #[arg(long)]
    #[serde(default)]
    pub speed: Option<f64>,
    /// Most degrees of tilt at amount 0.02 for this clip (default 1).
    #[arg(long)]
    #[serde(default)]
    pub rotation: Option<f64>,
}

fn punch_amount() -> f64 {
    0.1
}
fn punch_len() -> f64 {
    0.3
}
fn shake_amount() -> f64 {
    0.015
}
fn shake_len() -> f64 {
    0.35
}

pub fn punch(a: PunchArgs) -> Result<Value> {
    in_range("amount", a.amount, 0.0, 1.0, "0.1 = 10% zoom")?;
    in_range("len", a.len, 0.05, 10.0, "seconds to ease back")?;
    let point = match a.point.as_deref() {
        None => None,
        Some(&[x, y]) if (0.0..=1.0).contains(&x) && (0.0..=1.0).contains(&y) => Some((x, y)),
        Some(p) => bail!(
            "point is {p:?}; use X,Y with both from 0 to 1 (0,0 = top left, 1,1 = bottom right)"
        ),
    };
    let (c, at) = clip_times(&a.project, &a.clip, &a.at)?;
    let ops = fw_ai::camera::punch(&c, &at, a.amount, a.len, point)?;
    run_ops(&a.project, &ops, "punch")
}

pub fn shake(a: ShakeArgs) -> Result<Value> {
    in_range("amount", a.amount, 0.0, 0.2, "0.015 is a clean hit")?;
    in_range("len", a.len, 0.05, 10.0, "seconds to settle")?;
    let (c, at) = clip_times(&a.project, &a.clip, &a.at)?;
    let mut ops = vec![fw_ai::camera::shake(&c, &at, a.amount, a.len)];
    let extra = [
        ("shake_speed", a.speed, 60.0, "wobbles per second"),
        ("shake_rotation", a.rotation, 20.0, "degrees"),
    ];
    for (name, v, hi, hint) in extra {
        let Some(v) = v else { continue };
        in_range(name, v, 0.0, hi, hint)?;
        ops.push(Op::Set {
            clip: c.id.clone(),
            path: format!("transform.{name}"),
            value: json!(v),
        });
    }
    run_ops(&a.project, &ops, "shake")
}

/// Clip `id` and the timeline times `at` as seconds from its start; every
/// time must fall inside the clip.
fn clip_times(project: &std::path::Path, id: &str, at: &[f64]) -> Result<(Clip, Vec<f64>)> {
    let doc = Doc::open(project)?;
    let Some((ti, ci)) = doc.project.find_clip(id) else {
        bail!("no clip {id}; `info` lists the clip ids");
    };
    let track = &doc.project.tracks[ti];
    if track.kind == TrackKind::Audio {
        bail!("clip {id} is on an audio track; camera moves work on video track clips");
    }
    let c = &track.clips[ci];
    if at.is_empty() {
        bail!("give at least one timeline time in at, e.g. 1.5,3");
    }
    for &t in at {
        if !(t.is_finite() && t >= c.start - 1e-9 && t <= c.end() + 1e-9) {
            bail!(
                "time {t} is outside clip {id} ({:.3}-{:.3} s on the timeline); use timeline \
                 times inside it",
                c.start,
                c.end()
            );
        }
    }
    let local = at.iter().map(|t| (t - c.start).clamp(0.0, c.duration));
    Ok((c.clone(), local.collect()))
}

/// Errors unless `v` is a number from `lo` to `hi`.
fn in_range(name: &str, v: f64, lo: f64, hi: f64, hint: &str) -> Result<()> {
    if !(v.is_finite() && (lo..=hi).contains(&v)) {
        bail!("{name} is {v}; use a number from {lo} to {hi} ({hint})");
    }
    Ok(())
}
