//! The baked steps and their ffmpeg filter strings.

use anyhow::{Result, bail};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

use crate::encode::fps_str;

/// How hard the baked denoise works. The strength follows the noise
/// measured at the source size (see [`Denoise::filter`]).
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "lowercase")]
pub enum Denoise {
    #[default]
    Off,
    /// hqdn3d at 0.9 x the noise sigma: takes the edge off.
    Light,
    /// hqdn3d at 1.25 x the noise sigma.
    Medium,
    /// nlmeans at 0.8 x the noise sigma: slow, for very noisy footage.
    Strong,
}

impl Denoise {
    pub fn parse(s: &str) -> Result<Denoise> {
        Ok(match s.trim().to_ascii_lowercase().as_str() {
            "off" | "none" | "0" => Denoise::Off,
            "light" => Denoise::Light,
            "medium" => Denoise::Medium,
            "strong" => Denoise::Strong,
            _ => bail!("denoise must be off, light, medium or strong, not '{s}'"),
        })
    }

    pub fn name(self) -> &'static str {
        match self {
            Denoise::Off => "off",
            Denoise::Light => "light",
            Denoise::Medium => "medium",
            Denoise::Strong => "strong",
        }
    }

    /// The ffmpeg filter for noise `sigma` (8-bit luma steps at the source
    /// size, 0 = unknown), None when off. Fixed strengths fall far short:
    /// a 1280 px clip with sigma 7.5 kept 93 % of its noise under hqdn3d's
    /// defaults. The base strengths are the floor and the caps keep it
    /// natural.
    pub fn filter(self, sigma: f64) -> Option<String> {
        let s = |k: f64, base: f64, max: f64| r2((k * sigma).clamp(base, max));
        match self {
            Denoise::Off => None,
            Denoise::Light => Some(hqdn3d(s(0.9, 2.0, 8.0))),
            Denoise::Medium => Some(hqdn3d(s(1.25, 4.0, 12.0))),
            Denoise::Strong => Some(format!("nlmeans=s={}:p=7:r=9", s(0.8, 3.0, 12.0))),
        }
    }

    /// The ffmpeg filter this level needs, None when off.
    pub fn filter_name(self) -> Option<&'static str> {
        match self {
            Denoise::Off => None,
            Denoise::Strong => Some("nlmeans"),
            _ => Some("hqdn3d"),
        }
    }
}

/// hqdn3d with its own ratios: chroma 3/4 of luma, temporal 3/2 of spatial.
fn hqdn3d(luma: f64) -> String {
    format!(
        "hqdn3d={luma}:{}:{}:{}",
        r2(luma * 0.75),
        r2(luma * 1.5),
        r2(luma * 1.125)
    )
}

/// `v` rounded to 0.01, for short filter strings.
fn r2(v: f64) -> f64 {
    (v * 100.0).round() / 100.0
}

fn is_false(b: &bool) -> bool {
    !*b
}

/// Audio clean-up steps, run in this order.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(default)]
pub struct AudioClean {
    /// High-pass at 80 Hz against rumble and handling noise (speech).
    #[serde(skip_serializing_if = "is_false")]
    pub highpass: bool,
    /// Mains hum notches in Hz, e.g. `[50, 150]`.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub notch: Vec<f64>,
    /// FFT noise reduction (afftdn) for this noise floor in dBFS.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub denoise: Option<f64>,
}

impl AudioClean {
    pub fn is_empty(&self) -> bool {
        !self.highpass && self.notch.is_empty() && self.denoise.is_none()
    }

    /// The ffmpeg audio filters: hum goes before the FFT denoiser so its
    /// noise profile is not the hum.
    pub fn filters(&self) -> Vec<String> {
        let mut f = Vec::new();
        if self.highpass {
            f.push("highpass=f=80".to_string());
        }
        for hz in &self.notch {
            f.push(format!("bandreject=f={hz:.1}:width_type=h:width=4"));
        }
        if let Some(nf) = self.denoise {
            f.push(format!(
                "afftdn=nr=10:nf={:.0}:tn=1",
                nf.clamp(-80.0, -20.0)
            ));
        }
        f
    }
}

/// Steps that are baked into a new file.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(default)]
pub struct BakeSteps {
    pub denoise: Denoise,
    /// Noise sigma at the source size the denoise strength follows (0 =
    /// unknown: the base strength).
    pub noise: f64,
    pub stabilize: bool,
    /// New frame rate made by motion interpolation, 0 = keep the source rate.
    pub fps: f64,
    pub audio: AudioClean,
    /// Two-pass loudness normalisation target in LUFS.
    pub loudness: Option<f64>,
}

impl BakeSteps {
    pub fn is_empty(&self) -> bool {
        !self.has_video() && self.audio.is_empty() && self.loudness.is_none()
    }

    pub fn has_video(&self) -> bool {
        self.denoise != Denoise::Off || self.stabilize || self.fps > 0.0
    }
}

/// How the bake stabilises: vidstab (two passes) or deshake when this
/// ffmpeg has no vidstab.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Stabilizer {
    Vidstab,
    Deshake,
}

/// First vidstab pass: finds the camera motion and writes it to `trf`.
/// Denoising first keeps grain from looking like motion.
pub fn detect_filter(steps: &BakeSteps, trf: &str) -> String {
    let detect = format!("vidstabdetect=shakiness=5:accuracy=15:result={trf}");
    match steps.denoise.filter(steps.noise) {
        Some(d) => format!("{d},{detect}"),
        None => detect,
    }
}

/// Video filters of the main pass: stabilise, denoise, then new frames.
/// `fps` is the source rate, `w` x `h` its size.
pub fn video_filters(
    steps: &BakeSteps,
    stab: Option<Stabilizer>,
    trf: &str,
    fps: f64,
    (w, h): (u32, u32),
) -> Vec<String> {
    let mut f = Vec::new();
    match stab {
        Some(Stabilizer::Vidstab) => {
            // `copy` gives vidstabtransform frames of its own: on decoded
            // frames it can spoil the ones H.264 still predicts from, which
            // shows as square blocks a few frames later (ffmpeg 8.1).
            f.push("copy".to_string());
            // About half a second of smoothing each way; optzoom=1 picks one
            // zoom for the whole clip so no black borders show.
            let smoothing = (fps / 2.0).round().clamp(5.0, 60.0);
            f.push(format!(
                "vidstabtransform=input={trf}:smoothing={smoothing}:optzoom=1:interpol=bicubic"
            ));
        }
        Some(Stabilizer::Deshake) => {
            f.push("deshake".to_string());
            // Zoom in 4 % so the filled-in edges stay outside the picture.
            f.push("crop=trunc(iw*0.96/2)*2:trunc(ih*0.96/2)*2".to_string());
            f.push(format!("scale={w}:{h}:flags=bicubic"));
        }
        None => {}
    }
    f.extend(steps.denoise.filter(steps.noise));
    if steps.fps > 0.0 {
        // Two copies of the last frame let minterpolate fill the time the
        // last source frame is shown; the bake cuts the output to length.
        f.push("tpad=stop_mode=clone:stop=2".to_string());
        f.push(format!(
            "minterpolate=fps={}:mi_mode=mci:mc_mode=aobmc:me_mode=bidir:vsbmc=1",
            fps_str(steps.fps)
        ));
    }
    f
}

/// Loudness as loudnorm measures it in its first pass.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Measured {
    pub i: f64,
    pub tp: f64,
    pub lra: f64,
    pub thresh: f64,
    pub offset: f64,
}

/// Reads the JSON block loudnorm prints with `print_format=json`. None for
/// silence (loudnorm then prints `-inf`).
pub fn parse_loudnorm(stderr: &str) -> Option<Measured> {
    let start = stderr.rfind('{')?;
    let end = start + stderr[start..].find('}')?;
    let v: serde_json::Value = serde_json::from_str(&stderr[start..=end]).ok()?;
    let num = |k: &str| {
        v.get(k)?
            .as_str()?
            .trim()
            .parse::<f64>()
            .ok()
            .filter(|x| x.is_finite())
    };
    Some(Measured {
        i: num("input_i")?,
        tp: num("input_tp")?,
        lra: num("input_lra")?,
        thresh: num("input_thresh")?,
        offset: num("target_offset")?,
    })
}

/// Second loudnorm pass: linear gain to `target` LUFS with a -1.5 dBTP
/// ceiling. The range target is at least the measured one so loudnorm
/// can stay linear instead of compressing.
pub fn loudnorm_filter(target: f64, m: &Measured) -> String {
    let lra = (m.lra + 1.0).ceil().clamp(11.0, 50.0);
    format!(
        "loudnorm=I={target:.1}:TP=-1.5:LRA={lra:.0}:measured_I={:.2}:measured_TP={:.2}:\
         measured_LRA={:.2}:measured_thresh={:.2}:offset={:.2}:linear=true:print_format=none",
        m.i, m.tp, m.lra, m.thresh, m.offset
    )
}

/// Every step at once, for tests.
#[cfg(test)]
pub fn example() -> BakeSteps {
    BakeSteps {
        denoise: Denoise::Light,
        noise: 0.0,
        stabilize: true,
        fps: 60.0,
        audio: AudioClean {
            highpass: true,
            notch: vec![50.0, 150.0],
            denoise: Some(-48.4),
        },
        loudness: Some(-14.0),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn filter_chains() {
        let s = example();
        assert_eq!(
            video_filters(&s, Some(Stabilizer::Vidstab), "a.trf", 24.0, (1280, 534)),
            [
                "copy",
                "vidstabtransform=input=a.trf:smoothing=12:optzoom=1:interpol=bicubic",
                "hqdn3d=2:1.5:3:2.25",
                "tpad=stop_mode=clone:stop=2",
                "minterpolate=fps=60:mi_mode=mci:mc_mode=aobmc:me_mode=bidir:vsbmc=1",
            ]
        );
        assert_eq!(
            video_filters(&s, Some(Stabilizer::Deshake), "a.trf", 30.0, (640, 360))[..3],
            [
                "deshake",
                "crop=trunc(iw*0.96/2)*2:trunc(ih*0.96/2)*2",
                "scale=640:360:flags=bicubic"
            ]
        );
        assert_eq!(
            detect_filter(&s, "a.trf"),
            "hqdn3d=2:1.5:3:2.25,vidstabdetect=shakiness=5:accuracy=15:result=a.trf"
        );
        assert_eq!(
            s.audio.filters(),
            [
                "highpass=f=80",
                "bandreject=f=50.0:width_type=h:width=4",
                "bandreject=f=150.0:width_type=h:width=4",
                "afftdn=nr=10:nf=-48:tn=1",
            ]
        );
        let strong = BakeSteps {
            denoise: Denoise::Strong,
            ..Default::default()
        };
        assert_eq!(
            video_filters(&strong, None, "", 30.0, (640, 360)),
            ["nlmeans=s=3:p=7:r=9"]
        );
        assert!(BakeSteps::default().is_empty());
        assert!(
            Denoise::parse("loud")
                .unwrap_err()
                .to_string()
                .contains("light")
        );
    }

    #[test]
    fn denoise_follows_the_noise() {
        // Clean or unmeasured footage gets the base strengths ...
        assert_eq!(Denoise::Light.filter(0.0).unwrap(), "hqdn3d=2:1.5:3:2.25");
        // ... noisy footage a strength that matches its noise ...
        assert_eq!(
            Denoise::Medium.filter(8.0).unwrap(),
            "hqdn3d=10:7.5:15:11.25"
        );
        assert_eq!(
            Denoise::Strong.filter(8.0).unwrap(),
            "nlmeans=s=6.4:p=7:r=9"
        );
        // ... and a capped one, so misread texture never smears.
        assert_eq!(Denoise::Light.filter(40.0).unwrap(), "hqdn3d=8:6:12:9");
        assert_eq!(Denoise::Off.filter(8.0), None);
        assert_eq!(Denoise::Strong.filter_name(), Some("nlmeans"));
        assert_eq!(Denoise::Off.filter_name(), None);
    }

    #[test]
    fn loudnorm_passes() {
        let log = "[Parsed_loudnorm_0 @ 0x1]\n{\n\t\"input_i\" : \"-27.61\",\n\t\"input_tp\" : \"-4.47\",\n\
                   \t\"input_lra\" : \"18.06\",\n\t\"input_thresh\" : \"-39.20\",\n\
                   \t\"target_offset\" : \"0.58\"\n}\n";
        let m = parse_loudnorm(log).unwrap();
        assert_eq!((m.i, m.tp, m.lra), (-27.61, -4.47, 18.06));
        let f = loudnorm_filter(-14.0, &m);
        assert!(f.starts_with("loudnorm=I=-14.0:TP=-1.5:LRA=20:measured_I=-27.61:"));
        assert!(f.contains("offset=0.58:linear=true"));
        assert!(parse_loudnorm("{\"input_i\" : \"-inf\"}").is_none());
    }
}
