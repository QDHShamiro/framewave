//! Beat, tempo and drop detection for cutting to music.
//!
//! Onsets come from spectral flux, the tempo from the autocorrelation of
//! the onset curve, and the beat grid from dynamic programming (Ellis 2007),
//! which follows small tempo drifts without jumping between beats.

use std::sync::Arc;

use rustfft::{FftPlanner, num_complex::Complex};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

pub const RATE: u32 = 22_050;
const N: usize = 1024;
const HOP: usize = 512;

#[derive(Debug, Clone, Default, Serialize, Deserialize, JsonSchema)]
pub struct Beats {
    pub bpm: f64,
    /// Beat times in seconds.
    pub beats: Vec<f64>,
    /// First beat of each bar (every 4th beat, phase picked by accent).
    pub downbeats: Vec<f64>,
    /// Moments where the music gets much louder (drops, choruses).
    pub drops: Vec<f64>,
    /// Hits that are not necessarily on the grid (snares, claps).
    pub onsets: Vec<f64>,
}

impl Beats {
    /// Every `n`-th beat starting at `offset`, inside [from, to).
    pub fn pick(&self, n: usize, offset: usize, from: f64, to: f64) -> Vec<f64> {
        self.beats
            .iter()
            .copied()
            .filter(|t| *t >= from && *t < to)
            .enumerate()
            .filter(|(i, _)| i % n.max(1) == offset % n.max(1))
            .map(|(_, t)| t)
            .collect()
    }

    /// Nearest beat to `t`, if one is within `tol` seconds.
    pub fn snap(&self, t: f64, tol: f64) -> Option<f64> {
        self.beats
            .iter()
            .copied()
            .min_by(|a, b| (a - t).abs().total_cmp(&(b - t).abs()))
            .filter(|b| (b - t).abs() <= tol)
    }
}

fn frame_rate() -> f64 {
    RATE as f64 / HOP as f64
}

/// Spectral flux onset strength per hop, plus RMS energy per hop.
fn onset_curve(samples: &[f32]) -> (Vec<f64>, Vec<f64>) {
    if samples.len() < N {
        return (vec![], vec![]);
    }
    let fft: Arc<dyn rustfft::Fft<f32>> = FftPlanner::new().plan_fft_forward(N);
    let window: Vec<f32> = (0..N)
        .map(|i| 0.5 - 0.5 * (2.0 * std::f32::consts::PI * i as f32 / N as f32).cos())
        .collect();
    let frames = (samples.len() - N) / HOP + 1;
    let mut prev = vec![0f32; N / 2];
    let mut flux = Vec::with_capacity(frames);
    let mut low = Vec::with_capacity(frames);
    let mut energy = Vec::with_capacity(frames);
    // Bins below ~180 Hz: kick drums and bass notes mark the beat, while
    // noisy hats light up every bin and would win the full-band flux.
    let low_bins = (180.0 * N as f64 / RATE as f64).ceil() as usize;
    let mut buf = vec![Complex::new(0f32, 0f32); N];
    let mut scratch = vec![Complex::new(0f32, 0f32); fft.get_inplace_scratch_len()];
    for f in 0..frames {
        let s = &samples[f * HOP..f * HOP + N];
        for i in 0..N {
            buf[i] = Complex::new(s[i] * window[i], 0.0);
        }
        fft.process_with_scratch(&mut buf, &mut scratch);
        let (mut sum, mut bass) = (0f64, 0f64);
        for k in 1..N / 2 {
            let m = (1.0 + 100.0 * buf[k].norm()).ln();
            let d = (m - prev[k]).max(0.0) as f64;
            sum += d;
            if k <= low_bins {
                bass += d;
            }
            prev[k] = m;
        }
        flux.push(sum);
        low.push(bass);
        energy.push((s.iter().map(|x| (*x as f64).powi(2)).sum::<f64>() / N as f64).sqrt());
    }
    // Both bands count the same, so a song without kicks still works and
    // a kick outweighs a hat that only shows up in the full band.
    let (full, bass) = (hits(&flux), hits(&low));
    let mut on: Vec<f64> = full.iter().zip(&bass).map(|(f, b)| f + b).collect();
    normalise(&mut on);
    (on, energy)
}

/// Removes the slowly changing part so only hits remain, then normalises.
fn hits(flux: &[f64]) -> Vec<f64> {
    let w = (frame_rate() * 0.25) as usize;
    let local: Vec<f64> = moving_avg(flux, w);
    let mut on: Vec<f64> = flux
        .iter()
        .zip(&local)
        .map(|(f, l)| (f - l).max(0.0))
        .collect();
    normalise(&mut on);
    on
}

fn normalise(on: &mut [f64]) {
    let sd = (on.iter().map(|v| v * v).sum::<f64>() / on.len().max(1) as f64).sqrt();
    if sd > 1e-9 {
        on.iter_mut().for_each(|v| *v /= sd);
    }
}

/// Small Gaussian blur (sigma ~1 hop). A beat rarely lasts a whole number
/// of hops (120 BPM = 21.5 hops), so sharp onsets would only line up at
/// lags that happen to be near-integer and the wrong tempo could win.
fn soften(on: &[f64]) -> Vec<f64> {
    const K: [f64; 5] = [0.054, 0.242, 0.4, 0.242, 0.054];
    (0..on.len())
        .map(|i| {
            K.iter()
                .enumerate()
                .filter_map(|(j, w)| {
                    (i + j)
                        .checked_sub(2)
                        .and_then(|x| on.get(x))
                        .map(|v| v * w)
                })
                .sum()
        })
        .collect()
}

fn moving_avg(v: &[f64], half: usize) -> Vec<f64> {
    let mut pre = vec![0.0; v.len() + 1];
    for (i, x) in v.iter().enumerate() {
        pre[i + 1] = pre[i] + x;
    }
    (0..v.len())
        .map(|i| {
            let (a, b) = (i.saturating_sub(half), (i + half + 1).min(v.len()));
            (pre[b] - pre[a]) / (b - a) as f64
        })
        .collect()
}

/// Beat period in frames. A log-normal prior around 120 BPM avoids
/// picking half or double the tempo.
fn tempo(on: &[f64]) -> f64 {
    let soft = soften(on);
    let on = &soft[..];
    let fr = frame_rate();
    let (lo, hi) = ((fr * 60.0 / 200.0) as usize, (fr * 60.0 / 60.0) as usize);
    let score = |lag: usize| -> f64 {
        let ac: f64 = on
            .iter()
            .zip(&on[lag.min(on.len())..])
            .map(|(a, b)| a * b)
            .sum();
        let bpm = 60.0 * fr / lag as f64;
        let prior = (-0.5 * ((bpm / 120.0).log2() / 0.9).powi(2)).exp();
        ac * prior
    };
    let scores: Vec<f64> = (0..=hi + 1)
        .map(|l| {
            if l >= lo && l < on.len() {
                score(l)
            } else {
                0.0
            }
        })
        .collect();
    let best = (lo..=hi)
        .max_by(|a, b| scores[*a].total_cmp(&scores[*b]))
        .unwrap_or(lo + 1);
    // Parabolic refinement between neighbouring lags.
    let (a, b, c) = (scores[best - 1], scores[best], scores[best + 1]);
    let d = a - 2.0 * b + c;
    let off = if d.abs() > 1e-12 {
        (0.5 * (a - c) / d).clamp(-0.5, 0.5)
    } else {
        0.0
    };
    best as f64 + off
}

/// Dynamic-programming beat tracker.
fn track(on: &[f64], period: f64) -> Vec<usize> {
    let n = on.len();
    if n == 0 || period < 2.0 {
        return vec![];
    }
    let tight = 100.0;
    let mut score = vec![0f64; n];
    let mut back = vec![usize::MAX; n];
    for t in 0..n {
        let (lo, hi) = (
            (t as f64 - 2.0 * period).max(0.0) as usize,
            (t as f64 - period / 2.0).floor(),
        );
        let mut best = (0.0, usize::MAX);
        if hi >= 0.0 {
            let last = (hi as usize).min(t.saturating_sub(1));
            for (p, &sp) in score.iter().enumerate().take(last + 1).skip(lo) {
                let gap = (t - p) as f64 / period;
                let s = sp - tight * gap.ln().powi(2);
                if best.1 == usize::MAX || s > best.0 {
                    best = (s, p);
                }
            }
        }
        score[t] = on[t] + if best.1 == usize::MAX { 0.0 } else { best.0 };
        back[t] = best.1;
    }
    let tail = (n as f64 - period).max(0.0) as usize;
    let mut t = (tail..n)
        .max_by(|a, b| score[*a].total_cmp(&score[*b]))
        .unwrap_or(n - 1);
    let mut out = vec![t];
    while back[t] != usize::MAX {
        t = back[t];
        out.push(t);
    }
    out.reverse();
    // Leading beats picked from silence are not beats.
    let strong = |b: usize| {
        on[b.saturating_sub(1)..=(b + 1).min(n - 1)]
            .iter()
            .any(|v| *v > 0.3)
    };
    let first = out.iter().position(|&b| strong(b)).unwrap_or(0);
    out.split_off(first)
}

fn drops(energy: &[f64], beats: &[f64]) -> Vec<f64> {
    let fr = frame_rate();
    let w = (fr * 2.0) as usize;
    if energy.len() < 2 * w {
        return vec![];
    }
    let peak = energy.iter().cloned().fold(0.0, f64::max).max(1e-9);
    let mut out: Vec<f64> = Vec::new();
    let mut best: Option<(f64, f64)> = None;
    for i in w..energy.len() - w {
        let before = energy[i - w..i].iter().sum::<f64>() / w as f64;
        let after = energy[i..i + w].iter().sum::<f64>() / w as f64;
        let ratio = after / before.max(peak * 0.01);
        if ratio > 2.0 && after > peak * 0.35 {
            if best.is_none_or(|b| ratio > b.1) {
                best = Some((i as f64 / fr, ratio));
            }
        } else if let Some((t, _)) = best.take()
            && out.last().is_none_or(|l| t - l > 8.0)
        {
            out.push(t);
        }
    }
    if let Some((t, _)) = best
        && out.last().is_none_or(|l| t - l > 8.0)
    {
        out.push(t);
    }
    out.into_iter()
        .map(|t| {
            beats
                .iter()
                .copied()
                .min_by(|a, b| (a - t).abs().total_cmp(&(b - t).abs()))
                .filter(|b| (b - t).abs() < 0.4)
                .unwrap_or(t)
        })
        .map(crate::round)
        .collect()
}

/// Analyses mono audio sampled at [`RATE`].
pub fn analyze(samples: &[f32]) -> Beats {
    let (on, energy) = onset_curve(samples);
    if on.len() < 16 {
        return Beats::default();
    }
    let fr = frame_rate();
    let period = tempo(&on);
    let idx = track(&on, period);
    // The DP grid can sit up to a hop early or late; refine each beat to the
    // strongest onset within ±1 hop.
    let beats: Vec<f64> = idx
        .iter()
        .map(|&b| {
            let lo = b.saturating_sub(1);
            let hi = (b + 1).min(on.len() - 1);
            let m = (lo..=hi)
                .max_by(|x, y| on[*x].total_cmp(&on[*y]))
                .unwrap_or(b);
            crate::round((m as f64 * HOP as f64 + N as f64 / 2.0) / RATE as f64)
        })
        .collect();
    let bpm = if beats.len() > 4 {
        let span = beats[beats.len() - 1] - beats[0];
        60.0 * (beats.len() - 1) as f64 / span
    } else {
        60.0 * fr / period
    };
    let phase = (0..4)
        .max_by(|a, b| {
            let s = |p: usize| {
                idx.iter()
                    .skip(p)
                    .step_by(4)
                    .map(|&i| on[i] + energy[i] * 4.0)
                    .sum::<f64>()
            };
            s(*a).total_cmp(&s(*b))
        })
        .unwrap_or(0);
    let downbeats = beats.iter().copied().skip(phase).step_by(4).collect();
    let thresh = 1.5;
    let onsets = (2..on.len().saturating_sub(2))
        .filter(|&i| {
            on[i] > thresh
                && on[i] >= on[i - 1]
                && on[i] >= on[i + 1]
                && on[i] > on[i - 2]
                && on[i] > on[i + 2]
        })
        .map(|i| crate::round(i as f64 * HOP as f64 / RATE as f64))
        .collect();
    let drops = drops(&energy, &beats);
    Beats {
        bpm: (bpm * 10.0).round() / 10.0,
        beats,
        downbeats,
        drops,
        onsets,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Kick-like clicks at `bpm`, quiet for `quiet` seconds, then loud.
    fn clicks(bpm: f64, secs: f64, quiet: f64) -> Vec<f32> {
        let n = (secs * RATE as f64) as usize;
        let mut v = vec![0f32; n];
        let step = 60.0 / bpm;
        let mut t = 0.25;
        let mut seed = 1u32;
        while t < secs {
            let amp = if t < quiet { 0.12 } else { 0.9 };
            let s = (t * RATE as f64) as usize;
            for k in 0..2000.min(n - s.min(n)) {
                seed = seed.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
                let noise = (seed >> 9) as f32 / (1u32 << 23) as f32 - 0.5;
                let env = (-(k as f32) / 300.0).exp();
                v[s + k] += amp * env * ((k as f32 * 0.03).sin() + 0.3 * noise);
            }
            t += step;
        }
        if quiet > 0.0 {
            // A pad that only plays after the drop.
            let start = (quiet * RATE as f64) as usize;
            for (k, x) in v.iter_mut().enumerate().skip(start) {
                *x += 0.4 * (k as f32 * 0.02).sin();
            }
        }
        v
    }

    #[test]
    fn finds_tempo_and_grid() {
        for bpm in [92.0, 120.0, 128.0, 150.0] {
            let b = analyze(&clicks(bpm, 20.0, 0.0));
            assert!((b.bpm - bpm).abs() < 1.5, "want {bpm}, got {}", b.bpm);
            let step = 60.0 / bpm;
            for w in b.beats.windows(2) {
                assert!(
                    ((w[1] - w[0]) - step).abs() < 0.04,
                    "{bpm}: gap {}",
                    w[1] - w[0]
                );
            }
            assert!(
                (b.beats[0] - 0.25).abs() < 0.04,
                "{bpm}: first beat {} {:?}",
                b.beats[0],
                &b.beats[..4]
            );
            assert!(b.beats.len() as f64 > 19.0 / step);
        }
    }

    /// A pop/EDM bar: kick on every beat, open hats on the off-beats,
    /// quiet hats on every 16th and a bass line. Noise hats light up every
    /// FFT bin, so they dominate the onset curve.
    fn song(bpm: f64, secs: f64) -> Vec<f32> {
        let step = 60.0 / bpm;
        let mut seed = 7u32;
        let mut noise = || {
            seed = seed.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
            (seed >> 9) as f64 / (1u32 << 23) as f64 * 2.0 - 1.0
        };
        (0..(secs * RATE as f64) as usize)
            .map(|i| {
                let t = i as f64 / RATE as f64;
                let k = t % step;
                let kick = (std::f64::consts::TAU * (45.0 + 140.0 * (-k * 28.0).exp()) * k).sin()
                    * (-k * 7.0).exp();
                let off = (t + step / 2.0) % step;
                let six = (t + step / 4.0) % (step / 4.0);
                let n = noise();
                let hats = 0.12 * n * (-off * 45.0).exp() + 0.05 * n * (-six * 90.0).exp();
                let bass = 0.18 * (std::f64::consts::TAU * 55.0 * t).sin();
                (0.9 * kick + hats + bass) as f32
            })
            .collect()
    }

    #[test]
    fn sixteenth_hats_do_not_pull_the_tempo() {
        for bpm in [100.0, 120.0, 128.0, 140.0] {
            let b = analyze(&song(bpm, 30.0));
            assert!((b.bpm - bpm).abs() < 1.5, "want {bpm}, got {}", b.bpm);
            let step = 60.0 / bpm;
            let on_kick = b
                .beats
                .iter()
                .filter(|t| {
                    let d = *t % step;
                    d.min(step - d) < 0.05
                })
                .count();
            assert!(
                on_kick * 10 >= b.beats.len() * 9,
                "{bpm}: beats off the kick {:?}",
                &b.beats[..8]
            );
        }
    }

    #[test]
    fn finds_drop() {
        let b = analyze(&clicks(128.0, 24.0, 10.0));
        assert_eq!(b.drops.len(), 1, "{:?}", b.drops);
        assert!((b.drops[0] - 10.0).abs() < 0.6, "drop at {}", b.drops[0]);
    }
}
