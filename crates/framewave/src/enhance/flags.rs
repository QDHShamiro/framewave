//! The step flags of `enhance`, checked, and how they change a plan.

use anyhow::{Result, bail};
use fw_ai::enhance::{Choice, Step};
use fw_media::bake::Denoise;
use serde_json::{Value, json};

use super::EnhanceArgs;

/// The step flags; None = not given.
#[derive(Debug, Default)]
pub struct Flags {
    denoise: Option<Denoise>,
    sharpen: Option<f64>,
    deband: Option<bool>,
    color: Option<bool>,
    stabilize: Option<bool>,
    fps: Option<f64>,
    audio: Option<bool>,
    loudness: Option<Option<f64>>,
}

impl Flags {
    pub fn parse(a: &EnhanceArgs) -> Result<Flags> {
        let switch = |v: &Option<String>, flag, on| v.as_deref().map(|s| on_off(s, flag, on));
        Ok(Flags {
            denoise: a.denoise.as_deref().map(Denoise::parse).transpose()?,
            sharpen: a.sharpen.map(sharpen).transpose()?,
            deband: a.deband,
            color: switch(&a.color, "color", "auto").transpose()?,
            stabilize: a.stabilize,
            fps: a.fps.map(fps).transpose()?,
            audio: switch(&a.audio, "audio", "clean").transpose()?,
            loudness: a.loudness.map(loudness).transpose()?,
        })
    }

    pub fn any(&self) -> bool {
        self.denoise.is_some()
            || self.sharpen.is_some()
            || self.deband.is_some()
            || self.color.is_some()
            || self.stabilize.is_some()
            || self.fps.is_some()
            || self.audio.is_some()
            || self.loudness.is_some()
    }

    /// True when a flag sets the step behind an enhance effect.
    pub fn touches(&self, plugin: &str) -> bool {
        match plugin {
            "deband" => self.deband.is_some(),
            "levels" => self.color.is_some(),
            "sharpen" => self.sharpen.is_some(),
            _ => false,
        }
    }

    /// Puts the flags into the choice and the plan entries.
    pub fn apply(&self, c: &mut Choice, steps: &mut Vec<Step>) {
        let mut set = |name: &str, value: Value, on: bool| {
            steps.retain(|s| s.step != name);
            if on {
                steps.push(Step {
                    step: name.into(),
                    value,
                    reason: format!("set by --{name}"),
                });
            }
        };
        if let Some(d) = self.denoise {
            c.denoise = d;
            set("denoise", json!(d), d != Denoise::Off);
        }
        if let Some(v) = self.sharpen {
            c.sharpen = v;
            set("sharpen", json!(v), v > 0.0);
        }
        if let Some(v) = self.deband {
            c.deband = v;
            set("deband", json!(v), v);
        }
        if let Some(v) = self.color {
            c.color = v;
            set("color", json!("auto"), v);
        }
        if let Some(v) = self.stabilize {
            c.stabilize = v;
            set("stabilize", json!(v), v);
        }
        if let Some(v) = self.fps {
            c.fps = v;
            set("fps", json!(v), v > 0.0);
        }
        if let Some(v) = self.audio {
            c.audio = v;
            set("audio", json!("clean"), v);
        }
        if let Some(v) = self.loudness {
            c.loudness = v;
            set("loudness", json!(v), v.is_some());
        }
    }
}

fn on_off(s: &str, flag: &str, on: &str) -> Result<bool> {
    match s.trim().to_ascii_lowercase().as_str() {
        "off" | "none" | "false" => Ok(false),
        x if x == on || x == "on" || x == "true" => Ok(true),
        _ => bail!("{flag} must be {on} or off, not '{s}'"),
    }
}

fn sharpen(v: f64) -> Result<f64> {
    if !(0.0..=1.0).contains(&v) {
        bail!("sharpen must be 0..1 (0 = off, 0.3 is subtle), not {v}");
    }
    Ok(v)
}

fn fps(v: f64) -> Result<f64> {
    if v != 0.0 && !(24.0..=120.0).contains(&v) {
        bail!("fps must be 60 (any rate 24..120 works; 0 = off), not {v}");
    }
    Ok(v)
}

fn loudness(v: f64) -> Result<Option<f64>> {
    if v == 0.0 {
        return Ok(None);
    }
    if !(-70.0..=-5.0).contains(&v) {
        bail!(
            "loudness must be a LUFS target from -70 to -5 (-14 for social video, -23 for \
             broadcast) or 0 for off, not {v}"
        );
    }
    Ok(Some(v))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn flags_are_checked() {
        let e = on_off("maybe", "color", "auto").unwrap_err().to_string();
        assert!(e.contains("auto or off") && e.contains("maybe"), "{e}");
        assert!(on_off("Auto", "color", "auto").unwrap());
        assert!(!on_off("off", "audio", "clean").unwrap());
        assert!(sharpen(1.5).is_err() && sharpen(0.0).is_ok());
        assert!(fps(10.0).is_err() && fps(0.0).is_ok() && fps(60.0).is_ok());
        assert_eq!(loudness(0.0).unwrap(), None);
        assert!(loudness(-80.0).unwrap_err().to_string().contains("-14"));
    }

    #[test]
    fn flags_override_the_plan() {
        let mut c = Choice {
            sharpen: 0.3,
            deband: true,
            ..Default::default()
        };
        let mut steps = vec![Step {
            step: "sharpen".into(),
            value: json!(0.3),
            reason: "soft".into(),
        }];
        let f = Flags {
            sharpen: Some(0.0),
            fps: Some(60.0),
            ..Default::default()
        };
        f.apply(&mut c, &mut steps);
        assert_eq!((c.sharpen, c.fps, c.deband), (0.0, 60.0, true));
        assert_eq!(steps.len(), 1);
        assert_eq!(steps[0].reason, "set by --fps");
        assert!(f.any() && f.touches("sharpen") && !f.touches("deband"));
    }
}
