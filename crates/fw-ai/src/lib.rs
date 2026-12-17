//! Framewave edit helpers. Each helper analyses media and returns plain
//! [`fw_core::Op`] lists, so the result can be shown, changed or undone like
//! any other edit, by a person or by an AI agent.
//!
//! Everything runs offline on this PC.

pub mod beats;
pub mod camera;
pub mod captions;
pub mod enhance;
pub mod faces;
pub mod looks;
pub mod reframe;
pub mod silence;
pub mod social;
pub mod stickers;
pub mod transcript;

use std::path::Path;

use anyhow::Result;
use fw_core::Project;

pub use beats::Beats;
pub use transcript::{Transcript, Word};

/// The project's mixed audio as mono samples at `rate` Hz, from timeline 0.
pub fn timeline_audio(project: &Project, base: &Path, rate: u32) -> Result<Vec<f32>> {
    let mut p = project.clone();
    p.settings.sample_rate = rate;
    let mut mixer = fw_media::Mixer::new(&p, base)?;
    let frames = (p.duration() * rate as f64).ceil() as usize;
    let mut out = Vec::with_capacity(frames);
    let mut buf = vec![0f32; 8192];
    while out.len() < frames {
        let n = ((frames - out.len()) * 2).min(buf.len());
        mixer.render(&mut buf[..n])?;
        out.extend(
            buf[..n]
                .as_chunks::<2>()
                .0
                .iter()
                .map(|[l, r]| (l + r) * 0.5),
        );
    }
    Ok(out)
}

/// Mono audio of a single file (music for beat detection, for example).
pub fn file_audio(path: &Path, rate: u32) -> Result<Vec<f32>> {
    fw_media::decode_mono(path, rate, 0.0, None)
}

/// Writes 16-bit mono PCM WAV (for speech recognition tools).
pub fn write_wav(path: &Path, samples: &[f32], rate: u32) -> Result<()> {
    let data_len = (samples.len() * 2) as u32;
    let mut b = Vec::with_capacity(44 + data_len as usize);
    b.extend_from_slice(b"RIFF");
    b.extend_from_slice(&(36 + data_len).to_le_bytes());
    b.extend_from_slice(b"WAVEfmt ");
    b.extend_from_slice(&16u32.to_le_bytes());
    b.extend_from_slice(&1u16.to_le_bytes());
    b.extend_from_slice(&1u16.to_le_bytes());
    b.extend_from_slice(&rate.to_le_bytes());
    b.extend_from_slice(&(rate * 2).to_le_bytes());
    b.extend_from_slice(&2u16.to_le_bytes());
    b.extend_from_slice(&16u16.to_le_bytes());
    b.extend_from_slice(b"data");
    b.extend_from_slice(&data_len.to_le_bytes());
    for s in samples {
        b.extend_from_slice(&((s.clamp(-1.0, 1.0) * 32767.0) as i16).to_le_bytes());
    }
    std::fs::write(path, b)?;
    Ok(())
}

/// Merges overlapping or touching ranges and drops empty ones.
pub fn merge_ranges(mut r: Vec<(f64, f64)>, gap: f64) -> Vec<(f64, f64)> {
    r.retain(|(a, b)| b > a);
    r.sort_by(|a, b| a.0.total_cmp(&b.0));
    let mut out: Vec<(f64, f64)> = Vec::new();
    for (a, b) in r {
        match out.last_mut() {
            Some(last) if a <= last.1 + gap => last.1 = last.1.max(b),
            _ => out.push((a, b)),
        }
    }
    out
}

/// Ripple-deletes ranges. Ops go from the end backwards so earlier
/// ranges keep their times while later ones are removed.
pub fn delete_ops(ranges: &[(f64, f64)]) -> Vec<fw_core::Op> {
    let mut r = merge_ranges(ranges.to_vec(), 0.0);
    r.reverse();
    r.into_iter()
        .map(|(from, to)| fw_core::Op::DeleteRange {
            from: round(from),
            to: round(to),
            tracks: None,
            ripple: true,
        })
        .collect()
}

/// Rounds to 1 ms so the JSON stays readable.
pub fn round(v: f64) -> f64 {
    (v * 1000.0).round() / 1000.0
}
