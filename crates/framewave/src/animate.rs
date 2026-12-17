//! `animate`: one-click In / Out / Loop animations and text animations,
//! like the presets in CapCut.

use std::path::PathBuf;

use anyhow::{Result, anyhow, bail};
use clap::Args;
use fw_core::{Loop, Motion, Op, TextMotion};
use schemars::JsonSchema;
use serde::Deserialize;
use serde::de::DeserializeOwned;
use serde_json::{Value, json};

use crate::edit::run_ops;

/// Give a clip a ready-made animation. In / out presets: fade, pop,
/// zoom_in, zoom_out, slide_left, slide_right, slide_up, slide_down, whip,
/// spin, drop, rise, blur, swing, wipe_right, wipe_left, wipe_up, wipe_down.
/// Loops: pulse, heartbeat, float, swing, wiggle, shake, flicker, spin.
/// Text (letters/words): typewriter, words, pop, rise, karaoke, highlight,
/// blur_in, reveal, wave, glitch, bounce.
/// `none` removes that part. They stack on top of keyframes.
#[derive(Debug, Args, Deserialize, JsonSchema)]
pub struct AnimateArgs {
    /// Project file (`*.fw.json`).
    pub project: PathBuf,
    /// Clip id.
    pub clip: String,
    /// How the clip comes in (or `none`).
    #[arg(long = "in")]
    #[serde(rename = "in", default)]
    pub enter: Option<String>,
    /// Seconds for the in animation.
    #[arg(long, default_value_t = 0.5)]
    #[serde(default = "half")]
    pub in_duration: f64,
    /// How the clip goes out (or `none`).
    #[arg(long)]
    #[serde(default)]
    pub out: Option<String>,
    /// Seconds for the out animation.
    #[arg(long, default_value_t = 0.5)]
    #[serde(default = "half")]
    pub out_duration: f64,
    /// Movement repeated for the whole clip (or `none`).
    #[arg(long = "loop")]
    #[serde(rename = "loop", default)]
    pub repeat: Option<String>,
    /// Seconds per loop cycle.
    #[arg(long, default_value_t = 1.0)]
    #[serde(default = "one")]
    pub period: f64,
    /// Strength of in / out / loop, 1 = normal.
    #[arg(long, default_value_t = 1.0)]
    #[serde(default = "one")]
    pub amount: f64,
    /// Text animation for a text clip (or `none`).
    #[arg(long)]
    #[serde(default)]
    pub text: Option<String>,
    /// Seconds per letter / word; 0 = spread over the first 70% of the clip.
    #[arg(long, default_value_t = 0.0)]
    #[serde(default)]
    pub per: f64,
    /// Colour of the spoken word for karaoke / highlight.
    #[arg(long)]
    #[serde(default)]
    pub highlight: Option<String>,
}

fn half() -> f64 {
    0.5
}
fn one() -> f64 {
    1.0
}

/// `None` for "none", else the preset parsed from its snake_case name.
fn preset<T: DeserializeOwned>(name: &str, kind: &str, all: &[&str]) -> Result<Option<T>> {
    if name.eq_ignore_ascii_case("none") || name.is_empty() {
        return Ok(None);
    }
    let key = name.trim().to_lowercase().replace(['-', ' '], "_");
    serde_json::from_value(json!(key))
        .map(Some)
        .map_err(|_| anyhow!("unknown {kind} '{name}'; use one of: {}", all.join(", ")))
}

/// The text animation called `name`, `None` for `none`. The error lists
/// every name.
pub(crate) fn text_motion(name: &str) -> Result<Option<TextMotion>> {
    preset(name, "text animation", &as_refs(&names(&TextMotion::ALL)))
}

fn as_refs(v: &[String]) -> Vec<&str> {
    v.iter().map(String::as_str).collect()
}

fn names<T: serde::Serialize>(all: &[T]) -> Vec<String> {
    all.iter()
        .filter_map(|v| serde_json::to_value(v).ok()?.as_str().map(String::from))
        .collect()
}

pub fn animate(a: AnimateArgs) -> Result<Value> {
    let motions = names(&Motion::ALL);
    let loops = names(&Loop::ALL);
    let texts = names(&TextMotion::ALL);
    let set = |path: &str, value: Value| Op::Set {
        clip: a.clip.clone(),
        path: path.into(),
        value,
    };
    let mut ops = Vec::new();
    for (name, path, dur) in [
        (&a.enter, "animate.in", a.in_duration),
        (&a.out, "animate.out", a.out_duration),
    ] {
        if let Some(n) = name {
            let v = preset::<Motion>(n, "animation", &as_refs(&motions))?
                .map(|m| json!({"preset": m, "duration": dur.max(0.01), "amount": a.amount}));
            ops.push(set(path, v.unwrap_or(Value::Null)));
        }
    }
    if let Some(n) = &a.repeat {
        let v = preset::<Loop>(n, "loop", &as_refs(&loops))?
            .map(|l| json!({"preset": l, "period": a.period.max(0.05), "amount": a.amount}));
        ops.push(set("animate.loop", v.unwrap_or(Value::Null)));
    }
    if let Some(n) = &a.text {
        let v = text_motion(n)?.map(|s| {
            let mut o = json!({"style": s, "per": a.per.max(0.0)});
            if let Some(h) = &a.highlight {
                o["highlight"] = json!(h);
            }
            o
        });
        ops.push(set("text.anim", v.unwrap_or(Value::Null)));
    }
    if ops.is_empty() {
        bail!(
            "say what to animate: in, out, loop or text. In/out: {}. Loops: {}. Text: {}",
            motions.join(", "),
            loops.join(", "),
            texts.join(", ")
        );
    }
    run_ops(&a.project, &ops, "animate").map_err(|e| {
        if a.text.is_some() {
            e.context("text animations need a text clip")
        } else {
            e
        }
    })
}
