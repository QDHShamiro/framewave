//! `enhance`: measures what a clip needs (noise, softness, exposure, colour
//! cast, banding, shake, audio noise and hum) and plans subtle fixes, each
//! with the reason it was chosen. Heavy temporal steps are baked with
//! ffmpeg ([`fw_media::bake`]); the rest become normal clip effects.

mod color;
mod measure;
mod plan;
mod shake;
mod sound;

use std::path::Path;

use anyhow::Result;
use fw_media::{MediaInfo, VideoReader};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

use crate::round;
pub use color::*;
use measure::{ColorSums, Planes, median};
pub use plan::*;

/// Frames measured across the used range, and the analysis width.
const FRAMES: usize = 8;
const WIDTH: u32 = 640;
/// Shake is sampled at 10 fps over at most 3 s.
const SHAKE_FPS: f64 = 10.0;
const SHAKE_SECONDS: f64 = 3.0;
/// Audio is measured at 16 kHz over at most 30 s.
const AUDIO_RATE: u32 = 16_000;
const AUDIO_SECONDS: f64 = 30.0;

/// What [`analyze`] measured on a clip.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct Analysis {
    /// Frames measured and their size.
    pub frames: usize,
    pub size: [u32; 2],
    pub fps: f64,
    /// Noise sigma in 8-bit luma steps at `size`.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub noise: Option<f64>,
    /// Noise sigma at the source size, what the denoiser works on; only
    /// measured for a denoise. A smaller copy hides most of it (7.5 at
    /// 1280 px reads 2.7 at 640).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub noise_full: Option<f64>,
    /// Finest detail against the next octave: about 1 sharp, lower soft.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub sharpness: Option<f64>,
    /// Luma at 0.5 %, 50 % and 99.5 % of the pixels (0 = black, 1 = white).
    pub exposure: [f64; 3],
    /// Grey-world gains (r, g, b) that would make the mid-tones neutral.
    pub cast: [f64; 3],
    /// Mean chroma of the mid-tones (0 = grey).
    pub saturation: f64,
    /// Share of the picture with visible 8-bit banding.
    pub banding: f64,
    /// Camera shake: jitter in px at 1280 wide.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub shake: Option<f64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub audio: Option<Sound>,
}

/// What [`analyze`] measured on a clip's audio.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct Sound {
    /// Noise floor in dBFS: the quietest 10 % of 50 ms windows.
    pub floor: f64,
    /// Level of the loud parts in dBFS (90 % of the windows are quieter).
    pub level: f64,
    /// Integrated loudness estimate in LUFS.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub loudness: Option<f64>,
    /// Mains hum harmonics found, in Hz.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub hum: Vec<f64>,
    pub speech: bool,
}

/// Analysis size: at most 640 px wide, even sides.
fn analysis_size(w: u32, h: u32) -> (u32, u32) {
    let (w, h) = (w.max(2), h.max(2));
    let (aw, ah) = if w > WIDTH {
        (WIDTH, (h as f64 * WIDTH as f64 / w as f64).round() as u32)
    } else {
        (w, h)
    };
    ((aw & !1).max(2), (ah & !1).max(2))
}

/// Measures the part `from..to` (source seconds) of a media file.
pub fn analyze(path: &Path, info: &MediaInfo, from: f64, to: f64) -> Result<Analysis> {
    let (w, h) = analysis_size(info.width, info.height);
    let mut a = Analysis {
        size: [w, h],
        fps: round(info.fps),
        cast: [1.0; 3],
        ..Default::default()
    };
    if info.has_video {
        pictures(&mut a, path, info, from, to)?;
        a.shake = shake_px(path, info, (w as usize, h as usize), from, to)?;
    }
    if info.has_audio {
        a.audio = sound_of(path, from, to)?;
    }
    Ok(a)
}

/// Noise, sharpness, exposure, colour and banding over 8 frames.
fn pictures(a: &mut Analysis, path: &Path, info: &MediaInfo, from: f64, to: f64) -> Result<()> {
    let [w, h] = a.size;
    let mut reader = VideoReader::new(path, w, h, info.fps, info.duration);
    let (mut noise, mut sharp, mut band) = (Vec::new(), Vec::new(), Vec::new());
    let mut hist = [0u64; 256];
    let mut color = ColorSums::default();
    for k in 0..FRAMES {
        let t = from + (k as f64 + 0.5) / FRAMES as f64 * (to - from);
        let f = reader.frame_at(t)?;
        let Some(p) = Planes::i420(&f.data, f.width as usize, f.height as usize) else {
            continue;
        };
        let sigma = measure::noise_sigma(p.y, p.w, p.h);
        noise.extend(sigma);
        sharp.extend(measure::sharpness(p.y, p.w, p.h, sigma.unwrap_or(0.0)));
        band.push(measure::banding(p.y, p.w, p.h));
        measure::histogram(p.y, &mut hist);
        color.add(&p);
        a.frames += 1;
    }
    a.noise = median(noise).map(round);
    a.sharpness = median(sharp).map(round);
    a.banding = median(band).map_or(0.0, round);
    a.exposure = [0.005, 0.5, 0.995].map(|p| round(measure::percentile(&hist, p)));
    a.cast = color.gains().map(round);
    a.saturation = round(color.saturation());
    Ok(())
}

/// Adds the noise at the source size, which the denoise strength follows.
/// Only worth its full-size decode once a denoise is chosen.
pub fn add_full_noise(
    a: &mut Analysis,
    path: &Path,
    info: &MediaInfo,
    from: f64,
    to: f64,
) -> Result<()> {
    if a.noise_full.is_none() && info.has_video {
        a.noise_full = full_noise(path, info, a.size, from, to)?.or(a.noise);
    }
    Ok(())
}

/// Noise sigma at the source size over 3 of the frames. None when the
/// source is no bigger than the analysis size.
fn full_noise(
    path: &Path,
    info: &MediaInfo,
    [w, h]: [u32; 2],
    from: f64,
    to: f64,
) -> Result<Option<f64>> {
    let (fw, fh) = ((info.width & !1).max(2), (info.height & !1).max(2));
    if fw <= w && fh <= h {
        return Ok(None);
    }
    let mut reader = VideoReader::new(path, fw, fh, info.fps, info.duration);
    let mut noise = Vec::new();
    for k in [1, 4, 7] {
        let t = from + (k as f64 + 0.5) / FRAMES as f64 * (to - from);
        let f = reader.frame_at(t)?;
        if let Some(p) = Planes::i420(&f.data, f.width as usize, f.height as usize) {
            noise.extend(measure::noise_sigma(p.y, p.w, p.h));
        }
    }
    Ok(median(noise).map(round))
}

/// Jitter of the camera path over the middle (at most) 3 s at 10 fps, in
/// px at 1280 wide. None when the range is too short or too small.
fn shake_px(
    path: &Path,
    info: &MediaInfo,
    (w, h): (usize, usize),
    from: f64,
    to: f64,
) -> Result<Option<f64>> {
    let len = (to - from).min(SHAKE_SECONDS);
    let n = (len * SHAKE_FPS).floor() as usize + 1;
    let size = shake::crop_size(w, h);
    if n < 5 || size < 32 {
        return Ok(None);
    }
    let start = from + (to - from - len) / 2.0;
    let mut reader = VideoReader::new(path, w as u32, h as u32, SHAKE_FPS, info.duration);
    let mut cor = shake::Correlator::new(size);
    let mut cam = vec![(0.0, 0.0)];
    let mut prev: Option<Vec<_>> = None;
    for k in 0..n {
        let f = reader.frame_at(start + k as f64 / SHAKE_FPS)?;
        let spec = cor.spectrum(&f.data[..w * h], w, h);
        if let Some(p) = prev.as_deref() {
            let (dx, dy, strength) = cor.shift(p, &spec);
            // A weak match (a cut, a flash, a featureless frame) counts as still.
            let (dx, dy) = if strength < 0.05 {
                (0.0, 0.0)
            } else {
                (dx, dy)
            };
            let (x, y) = cam[cam.len() - 1];
            cam.push((x + dx, y + dy));
        }
        prev = Some(spec);
    }
    let scale = 1280.0 / w.max(h) as f64;
    Ok(Some(round(shake::jitter(&cam, 5) * scale)))
}

/// Noise floor, level, loudness, hum and speech over the middle (at most)
/// 30 s. None when there is less than half a second.
fn sound_of(path: &Path, from: f64, to: f64) -> Result<Option<Sound>> {
    let len = (to - from).min(AUDIO_SECONDS);
    let start = from + (to - from - len) / 2.0;
    let s = fw_media::decode_mono(path, AUDIO_RATE, start, Some(len))?;
    if s.len() < AUDIO_RATE as usize / 2 {
        return Ok(None);
    }
    let levels = sound::window_levels(&s, AUDIO_RATE);
    let n = if s.len() >= 16_384 { 16_384 } else { 4096 };
    let psd = sound::spectrum(&s, n);
    Ok(Some(Sound {
        floor: round(sound::level_at(&levels, 0.1)),
        level: round(sound::level_at(&levels, 0.9)),
        loudness: sound::loudness(&s, AUDIO_RATE).map(round),
        hum: sound::hum(&psd, AUDIO_RATE),
        speech: sound::speech(&levels, &psd, AUDIO_RATE),
    }))
}
