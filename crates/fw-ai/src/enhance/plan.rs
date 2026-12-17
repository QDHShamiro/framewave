//! The auto plan and how a choice of steps turns into clip effects and
//! bake steps.

use std::collections::BTreeMap;

use fw_core::{Anim, EffectRef};
use fw_media::bake::{AudioClean, BakeSteps, Denoise};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

use super::color::{Levels, auto_levels};
use super::{Analysis, Sound};
use crate::round;

/// Noise sigma (8-bit luma steps, measured at <= 640 px wide) from which
/// denoise is light, medium or strong. Set with noise added to a 1280 px
/// shot: fine grain (sigma 3.6 at full size) reads 1.1 and stays, visible
/// noise (5 to 7) reads 1.9 to 2.1, heavy noise (14) reads 4.3.
pub const DENOISE_LIGHT: f64 = 1.5;
pub const DENOISE_MEDIUM: f64 = 2.5;
pub const DENOISE_STRONG: f64 = 4.0;
/// Below this sharpness the picture looks soft and gets sharpened.
pub const SOFT: f64 = 0.35;
/// Share of the picture with 8-bit banding that gets debanded.
pub const BANDING: f64 = 0.05;
/// Shake (px of jitter at 1280 wide) from which the clip is stabilised.
pub const SHAKE: f64 = 1.5;
/// Audio noise floor (dBFS) above which the FFT denoiser runs.
pub const NOISE_FLOOR: f64 = -55.0;

fn is_false(b: &bool) -> bool {
    !*b
}

fn is_zero(v: &f64) -> bool {
    *v == 0.0
}

fn is_off(d: &Denoise) -> bool {
    *d == Denoise::Off
}

/// What `enhance` does to a clip, from the plan or the flags. Kept as the
/// clip's `enhance.settings` so a later run can change one step.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(default)]
pub struct Choice {
    #[serde(skip_serializing_if = "is_off")]
    pub denoise: Denoise,
    /// Sharpen amount 0..1 (0 = off).
    #[serde(skip_serializing_if = "is_zero")]
    pub sharpen: f64,
    #[serde(skip_serializing_if = "is_false")]
    pub deband: bool,
    /// Automatic white balance, levels and saturation.
    #[serde(skip_serializing_if = "is_false")]
    pub color: bool,
    #[serde(skip_serializing_if = "is_false")]
    pub stabilize: bool,
    /// New frame rate by motion interpolation (0 = keep).
    #[serde(skip_serializing_if = "is_zero")]
    pub fps: f64,
    /// Automatic high-pass, hum notch and noise reduction.
    #[serde(skip_serializing_if = "is_false")]
    pub audio: bool,
    /// Loudness target in LUFS.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub loudness: Option<f64>,
}

impl Choice {
    pub fn is_empty(&self) -> bool {
        *self == Choice::default()
    }

    /// As the `enhance.settings` map.
    pub fn to_map(&self) -> BTreeMap<String, Value> {
        match serde_json::to_value(self) {
            Ok(Value::Object(m)) => m.into_iter().collect(),
            _ => BTreeMap::new(),
        }
    }

    /// From an `enhance.settings` map; unknown or broken values are ignored.
    pub fn from_map(m: &BTreeMap<String, Value>) -> Choice {
        let obj: serde_json::Map<String, Value> = m.clone().into_iter().collect();
        serde_json::from_value(Value::Object(obj)).unwrap_or_default()
    }
}

/// One planned step and why.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct Step {
    pub step: String,
    pub value: Value,
    pub reason: String,
}

/// The auto plan: the choice, the steps with reasons, and why the other
/// steps were left out.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct Plan {
    pub choice: Choice,
    pub steps: Vec<Step>,
    pub skipped: Vec<String>,
}

impl Plan {
    fn take(&mut self, step: &str, value: Value, reason: String) {
        self.steps.push(Step {
            step: step.into(),
            value,
            reason,
        });
    }
}

/// The auto plan for a clip. Every rule is subtle by design: it fixes what
/// stands out and leaves intentional looks (dark scenes, strong casts,
/// black and white) alone. 60 fps and loudness only run when asked for.
pub fn plan(a: &Analysis) -> Plan {
    let mut p = Plan::default();
    plan_denoise(&mut p, a);
    plan_sharpen(&mut p, a);
    plan_deband(&mut p, a);
    match auto_levels(a) {
        (Some(l), why) => {
            p.choice.color = true;
            p.take("color", json!(l), why);
        }
        (None, why) => p.skipped.push(format!("color: {why}")),
    }
    match a.shake {
        Some(s) if s > SHAKE => {
            p.choice.stabilize = true;
            p.take(
                "stabilize",
                json!(true),
                format!("shake {s:.2} px > {SHAKE}"),
            );
        }
        Some(s) => p
            .skipped
            .push(format!("stabilize: shake {s:.2} px <= {SHAKE}")),
        None => {}
    }
    if let Some(s) = &a.audio {
        let (clean, why) = auto_audio(s);
        if clean.is_empty() {
            p.skipped.push(format!("audio: {why}"));
        } else {
            p.choice.audio = true;
            p.take("audio", json!(clean), why);
        }
    }
    p
}

fn plan_denoise(p: &mut Plan, a: &Analysis) {
    let Some(n) = a.noise else { return };
    let (level, at) = if n >= DENOISE_STRONG {
        (Denoise::Strong, DENOISE_STRONG)
    } else if n >= DENOISE_MEDIUM {
        (Denoise::Medium, DENOISE_MEDIUM)
    } else if n >= DENOISE_LIGHT {
        (Denoise::Light, DENOISE_LIGHT)
    } else {
        p.skipped
            .push(format!("denoise: noise sigma {n:.2} < {DENOISE_LIGHT}"));
        return;
    };
    p.choice.denoise = level;
    let why = format!("noise sigma {n:.2} >= {at} -> {}", level.name());
    p.take("denoise", json!(level), why);
}

fn plan_sharpen(p: &mut Plan, a: &Analysis) {
    let Some(s) = a.sharpness else { return };
    if s >= SOFT {
        p.skipped
            .push(format!("sharpen: sharpness {s:.2} >= {SOFT}"));
        return;
    }
    if p.choice.denoise == Denoise::Off && a.noise.is_some_and(|n| n >= DENOISE_LIGHT) {
        p.skipped
            .push("sharpen: soft but noisy and not denoised".into());
        return;
    }
    // 0.2 just under SOFT, up to 0.5 at half of it.
    let amount = round(0.2 + 0.3 * ((SOFT - s) / (SOFT / 2.0)).clamp(0.0, 1.0));
    p.choice.sharpen = amount;
    p.take(
        "sharpen",
        json!(amount),
        format!("sharpness {s:.2} < {SOFT}"),
    );
}

fn plan_deband(p: &mut Plan, a: &Analysis) {
    let b = a.banding;
    let denoised = matches!(p.choice.denoise, Denoise::Medium | Denoise::Strong);
    let why = if b > BANDING {
        format!("banding {b:.3} > {BANDING}")
    } else if denoised && b > BANDING / 2.0 {
        format!("banding {b:.3} and denoise smooths grain away")
    } else {
        p.skipped
            .push(format!("deband: banding {b:.3} <= {BANDING}"));
        return;
    };
    p.choice.deband = true;
    p.take("deband", json!(true), why);
}

/// Audio clean-up for `audio clean`: high-pass for speech, notches for
/// hum, and FFT noise reduction when the floor is above -55 dBFS and well
/// under the loud parts (so steady music is not taken for noise).
pub fn auto_audio(s: &Sound) -> (AudioClean, String) {
    let mut c = AudioClean::default();
    let mut why = Vec::new();
    if s.speech {
        c.highpass = true;
        why.push("speech -> high-pass 80 Hz".to_string());
    }
    if !s.hum.is_empty() {
        c.notch = s.hum.clone();
        why.push(format!("hum at {:?} Hz -> notch", s.hum));
    }
    if s.floor > NOISE_FLOOR && s.level - s.floor >= 15.0 {
        c.denoise = Some(s.floor);
        why.push(format!(
            "noise floor {:.1} dBFS > {NOISE_FLOOR} -> afftdn",
            s.floor
        ));
    }
    if why.is_empty() {
        why.push(format!(
            "floor {:.1} dBFS, no hum, no speech: nothing to clean",
            s.floor
        ));
    }
    (c, why.join(", "))
}

/// The concrete result of a choice: effects to put in front of the clip's
/// own, what to bake, and the step names for `enhance.steps`.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Resolved {
    pub effects: Vec<EffectRef>,
    pub bake: BakeSteps,
    pub steps: Vec<String>,
    /// Steps that were asked for but had nothing to do.
    pub notes: Vec<String>,
}

/// Plugin ids of the effects `enhance` owns, in the order it adds them.
pub const OWNED: [&str; 3] = ["deband", "levels", "sharpen"];

/// Turns a choice into effects and bake steps; `a` gives the automatic
/// colour and audio values.
pub fn resolve(c: &Choice, a: Option<&Analysis>) -> Resolved {
    let mut r = Resolved {
        bake: BakeSteps {
            denoise: c.denoise,
            stabilize: c.stabilize,
            fps: c.fps,
            loudness: c.loudness,
            ..Default::default()
        },
        ..Default::default()
    };
    if c.denoise != Denoise::Off {
        r.bake.noise = a.and_then(|a| a.noise_full).unwrap_or(0.0);
        r.steps.push(format!("denoise:{}", c.denoise.name()));
    }
    if c.deband {
        r.effects.push(effect("deband", &[]));
        r.steps.push("deband".into());
    }
    if c.color {
        match a.map(auto_levels) {
            Some((Some(l), _)) => {
                r.effects.push(levels_effect(&l));
                r.steps.push("levels".into());
            }
            Some((None, why)) => r.notes.push(format!("color: {why}")),
            None => r.notes.push("color: no analysis".into()),
        }
    }
    if c.sharpen > 0.0 {
        r.effects.push(effect("sharpen", &[("amount", c.sharpen)]));
        r.steps.push("sharpen".into());
    }
    if c.stabilize {
        r.steps.push("stabilize".into());
    }
    if c.fps > 0.0 {
        r.steps.push(format!("fps:{}", c.fps));
    }
    if c.audio {
        match a.and_then(|a| a.audio.as_ref()).map(auto_audio) {
            Some((clean, _)) if !clean.is_empty() => {
                r.bake.audio = clean;
                r.steps.push("audio:clean".into());
            }
            Some((_, why)) => r.notes.push(format!("audio: {why}")),
            None => r.notes.push("audio: the clip has no audio".into()),
        }
    }
    if let Some(l) = c.loudness {
        r.steps.push(format!("loudness:{l}"));
    }
    r
}

fn effect(plugin: &str, params: &[(&str, f64)]) -> EffectRef {
    EffectRef {
        plugin: plugin.into(),
        params: params
            .iter()
            .map(|(k, v)| (k.to_string(), Anim::Const(*v)))
            .collect(),
        disabled: false,
    }
}

/// The `levels` effect with only the params that differ from neutral.
fn levels_effect(l: &Levels) -> EffectRef {
    let d = Levels::default();
    let all = [
        ("black", l.black, d.black),
        ("white", l.white, d.white),
        ("gamma", l.gamma, d.gamma),
        ("red", l.red, d.red),
        ("green", l.green, d.green),
        ("blue", l.blue, d.blue),
        ("saturation", l.saturation, d.saturation),
    ];
    let set: Vec<(&str, f64)> = all
        .iter()
        .filter(|(_, v, d)| v != d)
        .map(|(k, v, _)| (*k, *v))
        .collect();
    effect("levels", &set)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn clean() -> Analysis {
        Analysis {
            frames: 8,
            size: [640, 360],
            fps: 30.0,
            noise: Some(0.8),
            noise_full: Some(0.8),
            sharpness: Some(0.9),
            exposure: [0.0, 0.45, 1.0],
            cast: [1.0; 3],
            saturation: 0.08,
            banding: 0.0,
            shake: Some(0.3),
            audio: Some(Sound {
                floor: -80.0,
                level: -20.0,
                loudness: Some(-18.0),
                hum: vec![],
                speech: false,
            }),
        }
    }

    #[test]
    fn clean_footage_is_left_alone() {
        let p = plan(&clean());
        assert!(p.choice.is_empty(), "{p:?}");
        assert!(p.steps.is_empty());
        assert_eq!(p.skipped.len(), 6, "{:?}", p.skipped);
    }

    #[test]
    fn denoise_levels_by_sigma() {
        for (sigma, want) in [
            (1.4, Denoise::Off),
            (1.5, Denoise::Light),
            (3.1, Denoise::Medium),
            (4.3, Denoise::Strong),
        ] {
            let a = Analysis {
                noise: Some(sigma),
                ..clean()
            };
            assert_eq!(plan(&a).choice.denoise, want, "sigma {sigma}");
        }
        let a = Analysis {
            noise: Some(3.1),
            noise_full: Some(8.0),
            ..clean()
        };
        let p = plan(&a);
        assert_eq!(p.steps[0].reason, "noise sigma 3.10 >= 2.5 -> medium");
        let bake = resolve(&p.choice, Some(&a)).bake;
        assert_eq!(
            bake.noise, 8.0,
            "the strength follows the noise at full size"
        );
    }

    #[test]
    fn sharpen_only_soft_and_not_noisy() {
        let soft = Analysis {
            sharpness: Some(0.3),
            ..clean()
        };
        let s = plan(&soft).choice.sharpen;
        assert!((0.2..=0.5).contains(&s), "{s}");
        let softer = Analysis {
            sharpness: Some(0.1),
            ..clean()
        };
        assert_eq!(plan(&softer).choice.sharpen, 0.5);
        // Soft and noisy: denoised first, then sharpened.
        let noisy = Analysis {
            noise: Some(2.0),
            ..soft.clone()
        };
        let p = plan(&noisy);
        assert_eq!(p.choice.denoise, Denoise::Light);
        assert!(p.choice.sharpen > 0.0);
    }

    #[test]
    fn deband_stabilize_and_audio() {
        let a = Analysis {
            banding: 0.2,
            shake: Some(2.4),
            audio: Some(Sound {
                floor: -48.0,
                level: -18.0,
                loudness: Some(-20.0),
                hum: vec![50.0, 100.0],
                speech: true,
            }),
            ..clean()
        };
        let p = plan(&a);
        assert!(p.choice.deband && p.choice.stabilize && p.choice.audio);
        assert_eq!(p.choice.fps, 0.0, "60 fps only on request");
        assert_eq!(p.choice.loudness, None, "loudness only on request");
        let r = resolve(&p.choice, Some(&a));
        assert_eq!(
            r.bake.audio,
            AudioClean {
                highpass: true,
                notch: vec![50.0, 100.0],
                denoise: Some(-48.0)
            }
        );
        assert_eq!(r.steps, ["deband", "stabilize", "audio:clean"]);
        // Steady music: a high floor close to the loud parts is not noise.
        let music = Sound {
            floor: -30.0,
            level: -22.0,
            loudness: None,
            hum: vec![],
            speech: false,
        };
        assert!(auto_audio(&music).0.is_empty());
    }

    #[test]
    fn effects_in_order_and_settings_round_trip() {
        let c = Choice {
            denoise: Denoise::Light,
            sharpen: 0.4,
            deband: true,
            color: true,
            fps: 60.0,
            ..Default::default()
        };
        let a = Analysis {
            exposure: [0.04, 0.4, 0.95],
            ..clean()
        };
        let r = resolve(&c, Some(&a));
        let ids: Vec<&str> = r.effects.iter().map(|e| e.plugin.as_str()).collect();
        assert_eq!(ids, ["deband", "levels", "sharpen"]);
        assert_eq!(r.effects[1].params.len(), 2, "only black and white");
        assert_eq!(
            r.steps,
            ["denoise:light", "deband", "levels", "sharpen", "fps:60"]
        );
        let m = c.to_map();
        assert_eq!(m.len(), 5);
        assert_eq!(m["denoise"], "light");
        assert_eq!(Choice::from_map(&m), c);
    }
}
