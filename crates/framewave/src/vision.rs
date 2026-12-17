//! `face`: finds and tracks faces in the video clips of a project.

use std::path::PathBuf;
use std::time::Instant;

use anyhow::{Result, bail};
use clap::Args;
use fw_ai::faces::{self, FaceSample};
use fw_core::{Clip, ClipKind, TrackKind};
use fw_vision::face::{DEFAULT_SIZE, FAST_SIZE, Face, FaceDetector};
use schemars::JsonSchema;
use serde::Deserialize;
use serde_json::{Value, json};

use crate::store::Doc;

/// Finds faces in the video clips, on this PC (run `setup face` once). Per
/// clip: samples at timeline times with the number of faces and the main
/// face (x, y = top-left corner, w, h, all 0..1 of the picture; null when
/// there is none) and the share of samples with a face. `reframe` aims at
/// the same main face. Results are cached in .framewave/faces next to the
/// project.
#[derive(Debug, Args, Deserialize, JsonSchema)]
pub struct FaceArgs {
    /// Project file (`*.fw.json`).
    pub project: PathBuf,
    /// Only this clip id (default: every video clip).
    #[arg(long)]
    pub clip: Option<String>,
    /// Samples per second, 0.1 to 30 (default 4).
    #[arg(long)]
    pub rate: Option<f64>,
    /// Smaller detector input (320x192): faster, misses small faces.
    #[arg(long)]
    #[serde(default)]
    pub fast: bool,
}

pub fn face(a: FaceArgs) -> Result<Value> {
    let doc = Doc::open(&a.project)?;
    let rate = a.rate.unwrap_or(faces::RATE);
    if !(0.1..=30.0).contains(&rate) {
        bail!("rate {rate}: use 0.1 to 30 samples per second (default 4)");
    }
    let clips = video_clips(&doc, a.clip.as_deref())?;
    let (w, h) = if a.fast { FAST_SIZE } else { DEFAULT_SIZE };
    let started = Instant::now();
    let mut detector = FaceDetector::new(w, h)?;
    let (mut out, mut samples, mut detected) = (Vec::new(), 0, 0);
    for c in clips {
        let Some(t) = faces::track_clip(&doc.base, c, &mut detector, rate)? else {
            continue;
        };
        samples += t.track.samples.len();
        detected += t.detected;
        out.push(json!({
            "clip": c.id,
            "samples": t.track.samples.iter().map(sample).collect::<Vec<_>>(),
            "found_share": fw_ai::round(t.track.found_share()),
            "cached": t.detected == 0,
        }));
    }
    let seconds = started.elapsed().as_secs_f64();
    Ok(json!({
        "clips": out,
        "detector": format!("{w}x{h}"),
        "samples": samples,
        "detected": detected,
        "seconds": fw_ai::round(seconds),
        "ms_per_sample": fw_ai::round(seconds * 1000.0 / samples.max(1) as f64),
    }))
}

/// The media clips on video tracks, or only clip `id`.
fn video_clips<'a>(doc: &'a Doc, id: Option<&str>) -> Result<Vec<&'a Clip>> {
    let all: Vec<&Clip> = doc
        .project
        .tracks
        .iter()
        .filter(|t| t.kind == TrackKind::Video)
        .flat_map(|t| &t.clips)
        .filter(|c| c.kind() == ClipKind::Media && c.src.is_some())
        .collect();
    let Some(id) = id else { return Ok(all) };
    match all.iter().find(|c| c.id == id) {
        Some(c) => Ok(vec![*c]),
        None => {
            let ids: Vec<&str> = all.iter().map(|c| c.id.as_str()).collect();
            bail!(
                "no video clip {id:?}: the video clips are [{}]",
                ids.join(", ")
            )
        }
    }
}

fn sample(s: &FaceSample) -> Value {
    json!({
        "t": fw_ai::round(s.t),
        "faces": s.faces.len(),
        "main": s.main.as_ref().map(rounded),
    })
}

fn rounded(f: &Face) -> Value {
    let r = |v: f32| fw_ai::round(v as f64);
    json!({ "x": r(f.x), "y": r(f.y), "w": r(f.w), "h": r(f.h), "score": r(f.score) })
}
