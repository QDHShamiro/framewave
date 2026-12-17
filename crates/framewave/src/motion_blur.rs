//! `motion-blur`: motion blur from movement, like the switch in After
//! Effects. On by default; moving clips are drawn several times across the
//! shutter and averaged.

use std::path::PathBuf;

use anyhow::{Result, bail};
use clap::Args;
use fw_core::Op;
use schemars::JsonSchema;
use serde::Deserialize;
use serde_json::{Value, json};

use crate::edit::run_ops;

/// Turn motion blur from movement on or off for the whole project or one
/// clip, and set the shutter. It is on by default: a clip that moves, turns
/// or zooms smears like a film camera; clips that stand still cost nothing.
#[derive(Debug, Args, Deserialize, JsonSchema)]
pub struct MotionBlurArgs {
    /// Project file (`*.fw.json`).
    pub project: PathBuf,
    /// `on` or `off`.
    #[arg(default_value = "on")]
    #[serde(default = "on")]
    pub state: String,
    /// Only this clip (else the whole project).
    #[arg(long)]
    #[serde(default)]
    pub clip: Option<String>,
    /// Shutter angle in degrees: 180 = film look, 360 = longest smear.
    #[arg(long)]
    #[serde(default)]
    pub angle: Option<f64>,
    /// Most samples per frame; 0 = automatic (more for faster moves).
    #[arg(long)]
    #[serde(default)]
    pub samples: Option<u32>,
}

fn on() -> String {
    "on".into()
}

pub fn motion_blur(a: MotionBlurArgs) -> Result<Value> {
    let on = match a.state.to_ascii_lowercase().as_str() {
        "on" | "true" | "yes" | "1" => true,
        "off" | "false" | "no" | "0" => false,
        s => bail!("state must be on or off, not '{s}'"),
    };
    let op = match a.clip {
        Some(clip) => {
            if a.angle.is_some() || a.samples.is_some() {
                bail!("angle and samples are project-wide; leave out --clip to set them");
            }
            Op::Set {
                clip,
                path: "motion_blur".into(),
                value: json!(on),
            }
        }
        None => Op::SetSettings {
            width: None,
            height: None,
            fps: None,
            background: None,
            motion_blur: Some(on),
            shutter_angle: a.angle,
            blur_samples: a.samples,
            loudness: None,
            true_peak: None,
        },
    };
    run_ops(&a.project, &[op], "motion-blur")
}
