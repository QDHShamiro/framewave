//! Loudness like a broadcast meter (ITU-R BS.1770-4 / EBU R128): K-weighted,
//! gated integrated loudness and 4x oversampled true peak.

use std::f64::consts::PI;
use std::io::Read;
use std::path::Path;

use anyhow::{Context, Result, bail};
use serde::Serialize;

use crate::dsp::Biquad;
use crate::proc;

/// Loudness of a stereo signal.
#[derive(Debug, Clone, Copy, Default, PartialEq, Serialize)]
pub struct Measurement {
    /// Integrated loudness in LUFS; `None` when nothing is above -70 LUFS.
    pub lufs: Option<f64>,
    /// Highest true peak in dBTP; `None` for digital silence.
    pub true_peak: Option<f64>,
    /// Highest sample in dBFS; `None` for digital silence.
    pub sample_peak: Option<f64>,
    /// Seconds measured.
    pub duration: f64,
}

impl Measurement {
    /// Rounded for reports: 0.01 dB and 1 ms.
    pub fn rounded(self) -> Measurement {
        let r = |v: f64| (v * 100.0).round() / 100.0;
        Measurement {
            lufs: self.lufs.map(r),
            true_peak: self.true_peak.map(r),
            sample_peak: self.sample_peak.map(r),
            duration: (self.duration * 1000.0).round() / 1000.0,
        }
    }
}

/// Integrated loudness, true peak and sample peak of a stereo stream.
pub struct Analyzer {
    meter: Meter,
    peaks: [PeakWindow; 2],
    up: Upsampler,
    true_peak: f64,
}

impl Analyzer {
    pub fn new(rate: u32) -> Analyzer {
        Analyzer {
            meter: Meter::new(rate),
            peaks: [PeakWindow::default(), PeakWindow::default()],
            up: Upsampler::new(),
            true_peak: 0.0,
        }
    }

    /// Adds interleaved stereo samples.
    pub fn push(&mut self, block: &[f32]) {
        self.meter.push(block);
        for f in block.as_chunks::<2>().0 {
            for (c, w) in self.peaks.iter_mut().enumerate() {
                w.push(f[c] as f64);
                self.true_peak = self.true_peak.max(self.up.interval_peak(w.window()));
            }
        }
    }

    pub fn finish(mut self) -> Measurement {
        // Run the last samples through the interpolator.
        for _ in 0..TAPS / 2 {
            for w in &mut self.peaks {
                w.push(0.0);
                self.true_peak = self.true_peak.max(self.up.interval_peak(w.window()));
            }
        }
        let db = |v: f64| (v > 0.0).then(|| 20.0 * v.log10());
        Measurement {
            lufs: self.meter.lufs(),
            true_peak: db(self.true_peak),
            sample_peak: db(self.meter.peak),
            duration: self.meter.frames as f64 / self.meter.rate as f64,
        }
    }
}

/// The two K-weighting stages (high shelf for the head, then the RLB
/// high-pass) for any sample rate, as in BS.1770-4.
fn k_weighting(rate: f64) -> [Biquad; 2] {
    let (f0, g, q) = (1681.974450955533, 3.999843853973347, 0.7071752369554196);
    let k = (PI * f0 / rate).tan();
    let vh = 10f64.powf(g / 20.0);
    let vb = vh.powf(0.4996667741545416);
    let a0 = 1.0 + k / q + k * k;
    let shelf = Biquad::new(
        [
            (vh + vb * k / q + k * k) / a0,
            2.0 * (k * k - vh) / a0,
            (vh - vb * k / q + k * k) / a0,
        ],
        [2.0 * (k * k - 1.0) / a0, (1.0 - k / q + k * k) / a0],
    );
    let (f0, q) = (38.13547087602444, 0.5003270373238773);
    let k = (PI * f0 / rate).tan();
    let a0 = 1.0 + k / q + k * k;
    let high_pass = Biquad::new(
        [1.0, -2.0, 1.0],
        [2.0 * (k * k - 1.0) / a0, (1.0 - k / q + k * k) / a0],
    );
    [shelf, high_pass]
}

/// Gated integrated loudness (BS.1770-4): 400 ms blocks every 100 ms, an
/// absolute gate at -70 LUFS and a relative gate 10 LU under the rest.
struct Meter {
    rate: u32,
    k: [[Biquad; 2]; 2],
    part: usize,
    energy: f64,
    filled: usize,
    /// Mean square of every finished 100 ms part (channels summed).
    parts: Vec<f64>,
    peak: f64,
    frames: u64,
}

impl Meter {
    fn new(rate: u32) -> Meter {
        let k = k_weighting(rate as f64);
        Meter {
            rate,
            k: [k, k],
            part: (rate as usize / 10).max(1),
            energy: 0.0,
            filled: 0,
            parts: Vec::new(),
            peak: 0.0,
            frames: 0,
        }
    }

    fn push(&mut self, block: &[f32]) {
        for f in block.as_chunks::<2>().0 {
            for (c, &s) in f.iter().enumerate() {
                let s = s as f64;
                self.peak = self.peak.max(s.abs());
                let [shelf, hp] = &mut self.k[c];
                let y = hp.run(shelf.run(s));
                self.energy += y * y;
            }
            self.filled += 1;
            if self.filled == self.part {
                self.parts.push(self.energy / self.part as f64);
                self.energy = 0.0;
                self.filled = 0;
            }
        }
        self.frames += (block.len() / 2) as u64;
    }

    fn lufs(&self) -> Option<f64> {
        let blocks = self.parts.windows(4).map(|w| w.iter().sum::<f64>() / 4.0);
        let loud: Vec<f64> = blocks.filter(|&z| block_lufs(z) > -70.0).collect();
        if loud.is_empty() {
            return None;
        }
        let gate = block_lufs(mean(&loud)) - 10.0;
        let kept: Vec<f64> = loud.into_iter().filter(|&z| block_lufs(z) > gate).collect();
        (!kept.is_empty()).then(|| block_lufs(mean(&kept)))
    }
}

fn block_lufs(z: f64) -> f64 {
    -0.691 + 10.0 * z.max(1e-30).log10()
}

fn mean(v: &[f64]) -> f64 {
    v.iter().sum::<f64>() / v.len().max(1) as f64
}

/// Samples the true-peak interpolator looks at: 8 before and 8 after a gap.
pub(crate) const TAPS: usize = 16;

/// 4x oversampling for true peaks: Hann-windowed sinc values at 1/4, 1/2
/// and 3/4 of the way between two samples.
pub(crate) struct Upsampler {
    taps: [[f64; TAPS]; 3],
}

impl Upsampler {
    pub(crate) fn new() -> Upsampler {
        let half = (TAPS / 2) as f64;
        let mut taps = [[0.0; TAPS]; 3];
        for (p, row) in taps.iter_mut().enumerate() {
            let d = (p + 1) as f64 / 4.0;
            for (j, t) in row.iter_mut().enumerate() {
                let x = d - (j as f64 - (half - 1.0));
                let sinc = (PI * x).sin() / (PI * x);
                *t = sinc * (0.5 + 0.5 * (PI * x / half).cos());
            }
            let sum: f64 = row.iter().sum();
            row.iter_mut().for_each(|t| *t /= sum);
        }
        Upsampler { taps }
    }

    /// Highest absolute value on the gap between the two middle samples of
    /// `w` (16 samples, oldest first), ends included.
    pub(crate) fn interval_peak(&self, w: &[f64]) -> f64 {
        let mid = TAPS / 2 - 1;
        let mut peak = w[mid].abs().max(w[mid + 1].abs());
        for row in &self.taps {
            let v: f64 = row.iter().zip(w).map(|(t, s)| t * s).sum();
            peak = peak.max(v.abs());
        }
        peak
    }
}

/// The last 16 samples of one channel, readable as one slice.
#[derive(Clone)]
pub(crate) struct PeakWindow {
    buf: [f64; 2 * TAPS],
    pos: usize,
}

impl Default for PeakWindow {
    fn default() -> Self {
        PeakWindow {
            buf: [0.0; 2 * TAPS],
            pos: 0,
        }
    }
}

impl PeakWindow {
    pub(crate) fn push(&mut self, s: f64) {
        self.buf[self.pos] = s;
        self.buf[self.pos + TAPS] = s;
        self.pos = (self.pos + 1) % TAPS;
    }

    pub(crate) fn window(&self) -> &[f64] {
        &self.buf[self.pos..self.pos + TAPS]
    }
}

/// Loudness of the audio of a media file (decoded to 48 kHz stereo).
pub fn measure_file(path: &Path) -> Result<Measurement> {
    const RATE: u32 = 48_000;
    let mut cmd = proc::ffmpeg();
    cmd.arg("-i").arg(path).args([
        "-vn",
        "-sn",
        "-ac",
        "2",
        "-ar",
        &RATE.to_string(),
        "-f",
        "f32le",
        "-",
    ]);
    let mut child = cmd.spawn().context("cannot start ffmpeg")?;
    let err = proc::drain_stderr(child.stderr.take());
    let mut stdout = child.stdout.take().context("no stdout")?;
    let mut a = Analyzer::new(RATE);
    let mut raw = vec![0u8; 64 * 1024];
    let mut held: Vec<u8> = Vec::new();
    let mut samples = Vec::new();
    loop {
        let n = match stdout.read(&mut raw) {
            Ok(0) | Err(_) => break,
            Ok(n) => n,
        };
        held.extend_from_slice(&raw[..n]);
        // Whole stereo frames only; the rest waits for the next read.
        let whole = held.len() / 8 * 8;
        samples.clear();
        samples.extend(
            held[..whole]
                .as_chunks::<4>()
                .0
                .iter()
                .map(|b| f32::from_le_bytes(*b)),
        );
        a.push(&samples);
        held.drain(..whole);
    }
    let status = child.wait()?;
    let msg = err.join().unwrap_or_default();
    if !status.success() {
        bail!("cannot read audio of {}: {}", path.display(), msg.trim());
    }
    Ok(a.finish().rounded())
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;

    pub(crate) const RATE: u32 = 48_000;

    /// Stereo sine, both channels alike.
    pub(crate) fn sine(freq: f64, amp: f64, secs: f64, phase: f64) -> Vec<f32> {
        let n = (secs * RATE as f64) as usize;
        (0..n)
            .flat_map(|i| {
                let v = (amp * (2.0 * PI * freq * i as f64 / RATE as f64 + phase).sin()) as f32;
                [v, v]
            })
            .collect()
    }

    pub(crate) fn measure(s: &[f32]) -> Measurement {
        let mut a = Analyzer::new(RATE);
        for b in s.chunks(9600) {
            a.push(b);
        }
        a.finish()
    }

    fn amp(db: f64) -> f64 {
        10f64.powf(db / 20.0)
    }

    #[test]
    fn sine_at_minus_23_dbfs_reads_minus_23_lufs() {
        // EBU Tech 3341 case 1: 1 kHz stereo sine at -23 dBFS.
        let m = measure(&sine(1000.0, amp(-23.0), 5.0, 0.0));
        let l = m.lufs.unwrap();
        assert!((l + 23.0).abs() < 0.1, "{l}");
        assert!((m.sample_peak.unwrap() + 23.0).abs() < 0.01);
        assert!((m.duration - 5.0).abs() < 1e-9);
    }

    #[test]
    fn quiet_parts_are_gated_out() {
        // EBU Tech 3341 case 3, shortened: -36 / -23 / -36 dBFS.
        let mut s = sine(1000.0, amp(-36.0), 3.0, 0.0);
        s.extend(sine(1000.0, amp(-23.0), 18.0, 0.0));
        s.extend(sine(1000.0, amp(-36.0), 3.0, 0.0));
        let l = measure(&s).lufs.unwrap();
        assert!((l + 23.0).abs() < 0.1, "{l}");
    }

    #[test]
    fn silence_has_no_loudness() {
        let m = measure(&vec![0.0; 2 * RATE as usize]);
        assert_eq!((m.lufs, m.true_peak, m.sample_peak), (None, None, None));
        // Below the -70 LUFS gate.
        let m = measure(&sine(1000.0, amp(-80.0), 2.0, 0.0));
        assert_eq!(m.lufs, None);
        assert!(m.true_peak.is_some());
    }

    #[test]
    fn true_peak_finds_peaks_between_samples() {
        // A quarter-rate sine at 45 degrees: every sample sits at 0.354 but
        // the wave peaks at 0.5 (-6.02 dBTP) between them. Faded in and out:
        // a hard start would ring above 0.5 for real.
        let mut s = sine(RATE as f64 / 4.0, 0.5, 1.0, PI / 4.0);
        let edge = 960;
        let frames = s.len() / 2;
        for i in 0..edge {
            let g = (0.5 - 0.5 * (PI * i as f64 / edge as f64).cos()) as f32;
            for c in 0..2 {
                s[2 * i + c] *= g;
                s[2 * (frames - 1 - i) + c] *= g;
            }
        }
        let m = measure(&s);
        let (tp, sp) = (m.true_peak.unwrap(), m.sample_peak.unwrap());
        assert!((sp + 9.03).abs() < 0.05, "sample peak {sp}");
        assert!((tp + 6.02).abs() < 0.1, "true peak {tp}");
    }
}
