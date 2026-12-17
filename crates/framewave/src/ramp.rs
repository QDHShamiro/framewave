//! `ramp`: speed curve presets (montage, hero, bullet, ...), like CapCut's
//! curve speed. Keeps the same footage by default, so the clip gets longer
//! with slow motion and shorter when it speeds up; later clips on the same
//! track move along.

use std::path::PathBuf;

use anyhow::{Result, bail};
use clap::Args;
use fw_core::{Anim, Op, Ramp, ramp_keep_source};
use schemars::JsonSchema;
use serde::Deserialize;
use serde_json::{Value, json};

use crate::edit::run_ops;
use crate::store::Doc;

/// Give a clip a speed ramp: montage (fast-slow-fast), hero (slow-mo in the
/// middle), bullet (very slow middle), flash_in, flash_out, speed_up,
/// slow_down, jump_cut; `none` sets speed back to 1. Keeps the same footage and
/// changes the clip length, unless `keep_length` is set.
#[derive(Debug, Args, Deserialize, JsonSchema)]
pub struct RampArgs {
    /// Project file (`*.fw.json`).
    pub project: PathBuf,
    /// Clip id.
    pub clip: String,
    /// Ramp preset or `none`.
    pub preset: String,
    /// 1 = normal, 2 = stronger, 0.5 = softer.
    #[arg(long, default_value_t = 1.0)]
    #[serde(default = "one")]
    pub strength: f64,
    /// Keep the clip length on the timeline (shows more or less footage).
    #[arg(long)]
    #[serde(default)]
    pub keep_length: bool,
}

fn one() -> f64 {
    1.0
}

fn names() -> String {
    Ramp::ALL
        .iter()
        .map(|r| {
            serde_json::to_value(r)
                .ok()
                .and_then(|v| v.as_str().map(String::from))
                .unwrap_or_default()
        })
        .collect::<Vec<_>>()
        .join(", ")
}

pub fn ramp(a: RampArgs) -> Result<Value> {
    let doc = Doc::open(&a.project)?;
    let Some(c) = doc.project.clip(&a.clip) else {
        bail!("no clip {}", a.clip);
    };
    let (speed, len) = if a.preset == "none" {
        // Back to normal speed, same footage.
        let used = c.speed.integral(c.duration);
        (
            Anim::one(),
            if a.keep_length {
                c.duration
            } else {
                used.max(0.05)
            },
        )
    } else {
        let Ok(r) = serde_json::from_value::<Ramp>(json!(a.preset)) else {
            bail!("unknown ramp {:?}; use one of: {}, none", a.preset, names());
        };
        if a.keep_length {
            (
                r.keys(c.duration, c.speed.at(0.0).max(0.01), a.strength),
                c.duration,
            )
        } else {
            ramp_keep_source(&c.speed, c.duration, r, a.strength)
        }
    };
    let mut ops = vec![Op::Set {
        clip: a.clip.clone(),
        path: "speed".into(),
        value: serde_json::to_value(&speed)?,
    }];
    let delta = len - c.duration;
    if delta.abs() > 1e-6 {
        ops.push(Op::Set {
            clip: a.clip.clone(),
            path: "duration".into(),
            value: json!(len),
        });
        // Ripple like CapCut: clips after this one on its track move along.
        let end = c.start + c.duration;
        if let Some((ti, _)) = doc.project.find_clip(&a.clip) {
            let mut after: Vec<_> = doc.project.tracks[ti]
                .clips
                .iter()
                .filter(|o| o.id != a.clip && o.start >= end - 1e-3)
                .map(|o| (o.id.clone(), o.start))
                .collect();
            after.sort_by(|x, y| x.1.total_cmp(&y.1));
            if delta > 0.0 {
                after.reverse();
            }
            ops.extend(after.into_iter().map(|(id, start)| Op::Move {
                clip: id,
                start: (start + delta).max(0.0),
                track: None,
            }));
        }
    }
    drop(doc);
    run_ops(&a.project, &ops, &format!("ramp {}", a.preset))
}

#[cfg(test)]
mod tests {
    use crate::tools::call;
    use serde_json::json;

    #[test]
    fn ramp_ripples_and_none_restores() {
        let dir = tempfile::tempdir().unwrap();
        let p = dir.path().join("r.fw.json");
        call("new", json!({ "project": p })).unwrap();
        call(
            "text",
            json!({ "project": p, "content": "a", "duration": 4.0 }),
        )
        .unwrap();
        call(
            "text",
            json!({ "project": p, "content": "b", "at": 4.0, "duration": 2.0 }),
        )
        .unwrap();
        call(
            "ramp",
            json!({ "project": p, "clip": "c1", "preset": "bullet" }),
        )
        .unwrap();
        let proj = fw_core::Project::load(&p).unwrap();
        let (c1, c2) = (proj.clip("c1").unwrap(), proj.clip("c2").unwrap());
        assert!(c1.duration > 5.0, "slow motion makes it longer");
        assert!(
            (c2.start - (c1.start + c1.duration)).abs() < 1e-6,
            "c2 follows"
        );
        assert!(
            call(
                "ramp",
                json!({ "project": p, "clip": "c1", "preset": "nope" })
            )
            .is_err()
        );
        call(
            "ramp",
            json!({ "project": p, "clip": "c1", "preset": "none" }),
        )
        .unwrap();
        let proj = fw_core::Project::load(&p).unwrap();
        assert!((proj.clip("c1").unwrap().duration - 4.0).abs() < 0.01);
        assert!((proj.clip("c2").unwrap().start - 4.0).abs() < 0.01);
    }
}
