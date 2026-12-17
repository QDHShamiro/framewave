//! Timeline markers: labelled times that tools and agents use as cut and
//! effect points. `beats --mark` writes a song's beats, bars, drops and
//! sections as markers.

use std::path::{Path, PathBuf};

use anyhow::{Result, anyhow};
use clap::Args;
use fw_ai::beats::Beats;
use fw_core::ops::label_matches;
use fw_core::{Marker, Op};
use schemars::JsonSchema;
use serde::Deserialize;
use serde_json::{Value, json};

use crate::store::Doc;

/// Labels `beats --mark` writes. A new run replaces the markers it wrote
/// (`auto`) and keeps your own, even ones with these labels.
const BEAT_MARKS: [&str; 4] = ["beat", "downbeat", "drop", "section:*"];

/// List, add, remove or clear timeline markers (labelled times in
/// seconds). Markers `beats --mark` wrote have `auto: true`. Runs --clear,
/// then --remove, then --add as one undo step and returns all markers.
#[derive(Debug, Args, Deserialize, JsonSchema)]
pub struct MarkersArgs {
    /// Project file (`*.fw.json`).
    pub project: PathBuf,
    /// Add a marker: `T` or `T:LABEL` with T in seconds, e.g. `12.5:chorus`.
    /// Repeat for more.
    #[arg(long)]
    #[serde(default)]
    pub add: Vec<String>,
    /// Remove the marker nearest to T seconds; it must be within one frame.
    /// Repeat for more.
    #[arg(long)]
    #[serde(default)]
    pub remove: Vec<f64>,
    /// Remove markers by label: an exact label, a prefix ending in `*`
    /// (`section:*`) or `all`.
    #[arg(long)]
    pub clear: Option<String>,
}

pub fn markers(a: MarkersArgs) -> Result<Value> {
    let mut doc = Doc::open(&a.project)?;
    let mut ops: Vec<Op> = a
        .clear
        .iter()
        .map(|l| Op::ClearMarkers {
            label: l.clone(),
            auto: false,
        })
        .collect();
    ops.extend(a.remove.iter().map(|&t| Op::RemoveMarker { t }));
    for s in &a.add {
        ops.push(parse_marker(s)?);
    }
    let mut v = if ops.is_empty() {
        json!({})
    } else {
        let applied = doc.edit(&ops, "markers")?;
        doc.report(&applied)
    };
    v["count"] = json!(doc.project.markers.len());
    v["markers"] = json!(doc.project.markers);
    Ok(v)
}

/// `T` or `T:LABEL` to the op that adds that marker.
fn parse_marker(s: &str) -> Result<Op> {
    let (t, label) = s.split_once(':').unwrap_or((s, ""));
    let t = t
        .trim()
        .parse::<f64>()
        .ok()
        .filter(|t| t.is_finite() && *t >= 0.0)
        .ok_or_else(|| {
            anyhow!(
                "bad --add value '{s}': use T or T:LABEL with T in seconds (0 or more), e.g. 12.5 or 12.5:chorus"
            )
        })?;
    Ok(Op::AddMarker {
        t,
        label: label.to_string(),
    })
}

/// Writes `b` into the project at `path` as markers, with music time 0 at
/// timeline time `offset`: `beat` or `downbeat` (bar start) on every beat,
/// `drop` on drops and `section:<kind>` on section starts. They are marked
/// `auto`, and the next run replaces them; all other markers stay.
pub fn mark_beats(path: &Path, b: &Beats, offset: f64) -> Result<Value> {
    let mut doc = Doc::open(path)?;
    let old = doc.project.markers.iter().filter(|m| ours(m)).count();
    let marks = beat_marks(b, offset);
    let added = marks.len();
    let mut ops: Vec<Op> = BEAT_MARKS
        .iter()
        .map(|l| Op::ClearMarkers {
            label: l.to_string(),
            auto: true,
        })
        .collect();
    ops.push(Op::AddMarkers { markers: marks });
    let applied = doc.edit(&ops, "beat markers")?;
    let mut v = doc.report(&applied);
    v["project"] = json!(path.display().to_string());
    v["added"] = json!(added);
    v["replaced"] = json!(old);
    Ok(v)
}

/// True for a marker an earlier `beats --mark` wrote.
fn ours(m: &Marker) -> bool {
    m.auto && BEAT_MARKS.iter().any(|p| label_matches(&m.label, p))
}

/// The beat, drop and section markers of `b`, shifted by `offset`; times
/// before the timeline start are left out.
fn beat_marks(b: &Beats, offset: f64) -> Vec<Marker> {
    let beats = b.beats.iter().map(|&t| {
        let label = if b.is_bar_start(t) {
            "downbeat"
        } else {
            "beat"
        };
        (t, label.to_string())
    });
    let drops = b.drops.iter().map(|&t| (t, "drop".to_string()));
    let sections = b
        .sections
        .iter()
        .map(|s| (s.from, format!("section:{}", s.kind.name())));
    beats
        .chain(drops)
        .chain(sections)
        .map(|(t, label)| (t + offset, label))
        .filter(|(t, _)| *t >= 0.0)
        .map(|(t, label)| Marker {
            t: fw_ai::round(t),
            label,
            auto: true,
        })
        .collect()
}
