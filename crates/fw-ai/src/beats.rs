//! Beat, tempo, drop and section detection for cutting to music.
//!
//! Onsets come from spectral flux, the tempo from the autocorrelation of
//! the onset curve, and the beat grid from dynamic programming (Ellis 2007),
//! which follows small tempo drifts without jumping between beats. A drop
//! is a beat where the bass (30-160 Hz) gets louder and stays louder, so a
//! riser or one loud kick does not count.

use std::ops::Range;
use std::sync::Arc;

use rustfft::{FftPlanner, num_complex::Complex};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

mod sections;

pub use sections::{Section, SectionKind};

pub const RATE: u32 = 22_050;
const N: usize = 1024;
const HOP: usize = 512;
/// A drop makes the bass at least this much louder, in dB.
pub const DROP_DB: f64 = 6.0;
/// Drops need this many beats (8 bars) to the next stronger drop.
const DROP_GAP: usize = 32;
/// Bass this many dB under the loudest beat of the mix counts as silence.
const SILENT_DB: f64 = 30.0;

#[derive(Debug, Clone, Default, Serialize, Deserialize, JsonSchema)]
pub struct Beats {
    pub bpm: f64,
    /// Beat times in seconds.
    pub beats: Vec<f64>,
    /// First beat of each bar (every 4th beat). The main drop starts a bar;
    /// without a clear drop the phase is picked by accent.
    pub downbeats: Vec<f64>,
    /// Beats where the bass gets at least 6 dB louder and stays louder,
    /// 8 bars or more apart, in time order.
    pub drops: Vec<f64>,
    /// Hits that are not necessarily on the grid (snares, claps).
    pub onsets: Vec<f64>,
    /// How much louder the bass gets at the main drop, in dB. From 6 dB up
    /// the drop is clear and listed in `drops`.
    #[serde(default)]
    pub drop_db: f64,
    /// Calm, build, drop and outro parts from the first beat to the end.
    #[serde(default)]
    pub sections: Vec<Section>,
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

    /// Bar starts: the downbeats.
    pub fn bars(&self) -> &[f64] {
        &self.downbeats
    }

    /// True when the main drop is clear: the bass jumps by [`DROP_DB`] or more.
    pub fn confident(&self) -> bool {
        self.drop_db >= DROP_DB
    }

    /// True when beat time `t` starts a bar.
    pub fn is_bar_start(&self, t: f64) -> bool {
        self.downbeats.iter().any(|d| (d - t).abs() < 1e-6)
    }

    /// Index of the first beat at or after `t`; with `bar`, the first one
    /// that starts a bar.
    pub fn first_beat(&self, t: f64, bar: bool) -> Option<usize> {
        self.beats
            .iter()
            .position(|&b| b >= t - 1e-6 && (!bar || self.is_bar_start(b)))
    }

    /// The kind of section playing at `t`, if the song has sections.
    pub fn section_at(&self, t: f64) -> Option<SectionKind> {
        self.sections
            .iter()
            .find(|s| s.from <= t && t < s.to)
            .map(|s| s.kind)
    }
}

/// Frame of the cut for a hit at `t` seconds: the frame boundary at or
/// before `t`, then `early` frames earlier, never below frame 0. Clips
/// built from frame numbers never drift, even at 29.97 fps.
pub fn cut_frame(t: f64, fps: f64, early: u32) -> i64 {
    ((t * fps + 1e-6).floor() as i64 - i64::from(early)).max(0)
}

/// [`cut_frame`] in seconds. Never late: `0 <= t - cut < 1/fps`, plus the
/// `early` frames.
pub fn cut_time(t: f64, fps: f64, early: u32) -> f64 {
    cut_frame(t, fps, early) as f64 / fps
}

fn frame_rate() -> f64 {
    RATE as f64 / HOP as f64
}

/// Centre of hop `i`'s window, in seconds.
fn hop_time(i: usize) -> f64 {
    (i as f64 * HOP as f64 + N as f64 / 2.0) / RATE as f64
}

/// First FFT bin at or above `hz`.
fn bin(hz: f64) -> usize {
    (hz * N as f64 / RATE as f64).ceil() as usize
}

/// Curves per hop.
#[derive(Default)]
struct Curves {
    /// Onset strength: spectral flux of the full and the low band.
    on: Vec<f64>,
    /// Mean square of the samples.
    power: Vec<f64>,
    /// Power from 30 to 160 Hz, where drops show.
    bass: Vec<f64>,
    /// Power above 3 kHz, where risers and hats show.
    high: Vec<f64>,
}

fn curves(samples: &[f32]) -> Curves {
    let mut c = Curves::default();
    if samples.len() < N {
        return c;
    }
    let fft: Arc<dyn rustfft::Fft<f32>> = FftPlanner::new().plan_fft_forward(N);
    let window: Vec<f32> = (0..N)
        .map(|i| 0.5 - 0.5 * (2.0 * std::f32::consts::PI * i as f32 / N as f32).cos())
        .collect();
    let frames = (samples.len() - N) / HOP + 1;
    let mut prev = vec![0f32; N / 2];
    let mut flux = Vec::with_capacity(frames);
    let mut low = Vec::with_capacity(frames);
    // Bins below ~180 Hz: kick drums and bass notes mark the beat, while
    // noisy hats light up every bin and would win the full-band flux.
    let low_bins = bin(180.0);
    let (bass, high) = (bin(30.0)..bin(160.0), bin(3000.0));
    // Band power on the same scale as the mean square (Hann window).
    let scale = 3.0 * (N * N) as f64 / 16.0;
    let mut buf = vec![Complex::new(0f32, 0f32); N];
    let mut scratch = vec![Complex::new(0f32, 0f32); fft.get_inplace_scratch_len()];
    for f in 0..frames {
        let s = &samples[f * HOP..f * HOP + N];
        for i in 0..N {
            buf[i] = Complex::new(s[i] * window[i], 0.0);
        }
        fft.process_with_scratch(&mut buf, &mut scratch);
        let (mut sum, mut lows, mut b, mut h) = (0f64, 0f64, 0f64, 0f64);
        for k in 1..N / 2 {
            let p = buf[k].norm_sqr() as f64;
            if bass.contains(&k) {
                b += p;
            } else if k >= high {
                h += p;
            }
            let m = (1.0 + 100.0 * buf[k].norm()).ln();
            let d = (m - prev[k]).max(0.0) as f64;
            sum += d;
            if k <= low_bins {
                lows += d;
            }
            prev[k] = m;
        }
        flux.push(sum);
        low.push(lows);
        c.bass.push(b / scale);
        c.high.push(h / scale);
        c.power
            .push(s.iter().map(|x| (*x as f64).powi(2)).sum::<f64>() / N as f64);
    }
    // Both bands count the same, so a song without kicks still works and
    // a kick outweighs a hat that only shows up in the full band.
    let (full, bass) = (hits(&flux), hits(&low));
    c.on = full.iter().zip(&bass).map(|(f, b)| f + b).collect();
    normalise(&mut c.on);
    c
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

/// The DP grid can sit up to a hop early or late: the strongest onset
/// within ±1 hop of beat hop `b`.
fn refine(on: &[f64], b: usize) -> usize {
    let (lo, hi) = (b.saturating_sub(1), (b + 1).min(on.len() - 1));
    (lo..=hi)
        .max_by(|x, y| on[*x].total_cmp(&on[*y]))
        .unwrap_or(b)
}

/// Average beat length in seconds (0 with fewer than two beats).
fn beat_len(beats: &[f64]) -> f64 {
    match beats {
        [a, .., z] => (z - a) / (beats.len() - 1) as f64,
        _ => 0.0,
    }
}

/// Hops whose window centre lies in [a, b - N/RATE). A window that reaches
/// past `b` (or past a beat found up to a hop late) hears what comes after
/// it, so a loud hit right after the range would leak in.
fn span(a: f64, b: f64, len: usize) -> Range<usize> {
    let at = |t: f64| {
        let i = ((t * RATE as f64 - N as f64 / 2.0) / HOP as f64).ceil();
        (i.max(0.0) as usize).min(len)
    };
    let from = at(a);
    from..at(b - N as f64 / RATE as f64).max(from)
}

/// Mean power of `v` over [a, b) in dB, from the hops of [`span`]; -120
/// when no hop falls inside.
fn level(v: &[f64], a: f64, b: f64) -> f64 {
    let r = span(a, b, v.len());
    if r.is_empty() {
        return -120.0;
    }
    let n = r.len() as f64;
    let mean = v[r].iter().sum::<f64>() / n;
    10.0 * mean.max(1e-12).log10()
}

/// How much louder the bass gets at each beat, in dB rounded to 0.1: the
/// quieter of the next two beats against the two beats before, so one
/// loud kick does not count. Beats within two beats of either end get none.
fn rises(c: &Curves, beats: &[f64]) -> Vec<f64> {
    let (n, beat) = (beats.len(), beat_len(beats));
    // Bass this far under the loudest beat of the mix is no bass at all, so
    // the noise of a near-silent bass band cannot look like a rise.
    let floor = beats
        .iter()
        .map(|&b| level(&c.power, b, b + beat))
        .fold(f64::NEG_INFINITY, f64::max)
        - SILENT_DB;
    let bass = |a: f64, b: f64| level(&c.bass, a, b).max(floor);
    (0..n)
        .map(|i| {
            if i < 2 || i + 2 >= n {
                return f64::NEG_INFINITY;
            }
            let b = beats[i];
            let after = bass(b, b + beat).min(bass(b + beat, b + 2.0 * beat));
            ((after - bass(b - 2.0 * beat, b)) * 10.0).round() / 10.0
        })
        .collect()
}

/// The beat with the largest rise, the earliest on ties.
fn strongest(rise: &[f64]) -> Option<usize> {
    (0..rise.len())
        .filter(|&i| rise[i].is_finite())
        .reduce(|a, b| if rise[b] > rise[a] { b } else { a })
}

/// Beats that rise by [`DROP_DB`] or more, strongest first, each 8 bars
/// away from every stronger one that was kept. Returned in time order.
fn pick_drops(rise: &[f64]) -> Vec<usize> {
    let mut order: Vec<usize> = (0..rise.len()).filter(|&i| rise[i] >= DROP_DB).collect();
    order.sort_by(|a, b| rise[*b].total_cmp(&rise[*a]).then(a.cmp(b)));
    let mut out: Vec<usize> = Vec::new();
    for i in order {
        if out.iter().all(|o| o.abs_diff(i) >= DROP_GAP) {
            out.push(i);
        }
    }
    out.sort_unstable();
    out
}

/// Bar phase by accent: the beat of four that is hit hardest.
fn accent_phase(idx: &[usize], c: &Curves) -> usize {
    let s = |p: usize| {
        idx.iter()
            .skip(p)
            .step_by(4)
            .map(|&i| c.on[i] + c.power[i].sqrt() * 4.0)
            .sum::<f64>()
    };
    (0..4).max_by(|a, b| s(*a).total_cmp(&s(*b))).unwrap_or(0)
}

/// Peaks of the onset curve well above its average.
fn onsets(on: &[f64]) -> Vec<f64> {
    let thresh = 1.5;
    (2..on.len().saturating_sub(2))
        .filter(|&i| {
            on[i] > thresh
                && on[i] >= on[i - 1]
                && on[i] >= on[i + 1]
                && on[i] > on[i - 2]
                && on[i] > on[i + 2]
        })
        .map(|i| crate::round(hop_time(i)))
        .collect()
}

/// Analyses mono audio sampled at [`RATE`].
pub fn analyze(samples: &[f32]) -> Beats {
    let c = curves(samples);
    if c.on.len() < 16 {
        return Beats::default();
    }
    let period = tempo(&c.on);
    let idx = track(&c.on, period);
    let beats: Vec<f64> = idx
        .iter()
        .map(|&b| crate::round(hop_time(refine(&c.on, b))))
        .collect();
    let bpm = if beats.len() > 4 {
        60.0 / beat_len(&beats)
    } else {
        60.0 * frame_rate() / period
    };
    let rise = rises(&c, &beats);
    let main = strongest(&rise);
    let drop_db = main.map_or(0.0, |i| rise[i]);
    // A drop lands on the first beat of a bar.
    let phase = match main {
        Some(i) if drop_db >= DROP_DB => i % 4,
        _ => accent_phase(&idx, &c),
    };
    let mut b = Beats {
        bpm: (bpm * 10.0).round() / 10.0,
        downbeats: beats.iter().copied().skip(phase).step_by(4).collect(),
        drops: pick_drops(&rise).into_iter().map(|i| beats[i]).collect(),
        onsets: onsets(&c.on),
        drop_db,
        beats,
        sections: Vec::new(),
    };
    b.sections = sections::split(&c, &b, crate::round(samples.len() as f64 / RATE as f64));
    b
}

#[cfg(test)]
mod tests {
    use std::f64::consts::TAU;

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
                let kick = (TAU * (45.0 + 140.0 * (-k * 28.0).exp()) * k).sin() * (-k * 7.0).exp();
                let off = (t + step / 2.0) % step;
                let six = (t + step / 4.0) % (step / 4.0);
                let n = noise();
                let hats = 0.12 * n * (-off * 45.0).exp() + 0.05 * n * (-six * 90.0).exp();
                let bass = 0.18 * (TAU * 55.0 * t).sin();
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

    /// Noise in [-1, 1].
    fn noise(seed: &mut u32) -> f64 {
        *seed = seed.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
        (*seed >> 9) as f64 / (1u32 << 23) as f64 * 2.0 - 1.0
    }

    /// A kick `k` seconds after it hits: a falling sine gone within a beat.
    fn kick(k: f64) -> f64 {
        (TAU * (45.0 + 140.0 * (-k * 28.0).exp()) * k).sin() * (-k * 10.0).exp()
    }

    fn render(secs: f64, mut f: impl FnMut(f64) -> f64) -> Vec<f32> {
        (0..(secs * RATE as f64) as usize)
            .map(|i| f(i as f64 / RATE as f64) as f32)
            .collect()
    }

    /// 120 BPM from `lead` s: beat `n` at lead + n/2, bar `n` at lead + 2n.
    /// Bars 0-7: hats on every beat and one loud 55 Hz hit on beat 8 (a
    /// decoy: full bass at once, gone within a beat). Bars 8-11: a rising
    /// noise riser. Bars 12-17: the drop, kicks and a 55 Hz bass from beat
    /// 48. Bars 18-21: a quiet outro.
    fn edm_from(lead: f64) -> Vec<f32> {
        let mut seed = 3;
        let boom = |k: f64| (TAU * 55.0 * k).sin() * (-k * 10.0).exp();
        render(44.0 + lead, |t| {
            let s = t - lead;
            if s < 0.0 {
                return 0.0;
            }
            let (k, bar) = (s % 0.5, (s / 2.0) as usize);
            let hat = 0.15 * noise(&mut seed) * (-k * 45.0).exp();
            hat + match bar {
                2 => 0.9 * boom(s - 4.0),
                8..=11 => 0.35 * (s - 16.0) / 8.0 * noise(&mut seed),
                12..=17 => 0.9 * kick(k) + 0.3 * (TAU * 55.0 * t).sin(),
                18.. => 0.15 * kick(k),
                _ => 0.0,
            }
        })
    }

    /// [`edm_from`] with the first beat at 0.25 s.
    fn edm() -> Vec<f32> {
        edm_from(0.25)
    }

    #[test]
    fn finds_the_drop_past_a_decoy_and_a_riser() {
        // Thirds of a hop apart, so the decoy hits at every phase of the
        // STFT grid, also just after a window that ends past the beat.
        for third in 0..3_u8 {
            let lead = 0.25 + f64::from(third) * HOP as f64 / RATE as f64 / 3.0;
            let b = analyze(&edm_from(lead));
            assert!((b.bpm - 120.0).abs() < 1.5, "bpm {}", b.bpm);
            assert_eq!(b.drops.len(), 1, "lead {lead}: drops {:?}", b.drops);
            let want = lead + 24.0;
            assert!((b.drops[0] - want).abs() <= 0.5, "drop {:?}", b.drops);
            assert!(b.drop_db >= DROP_DB, "drop_db {}", b.drop_db);
            assert!(b.confident());
            assert!(b.is_bar_start(b.drops[0]), "the drop starts a bar");
            assert!(!b.onsets.is_empty());
        }
    }

    #[test]
    fn sections_run_calm_build_drop_outro() {
        use SectionKind::*;
        let b = analyze(&edm());
        let kinds: Vec<SectionKind> = b.sections.iter().map(|s| s.kind).collect();
        assert_eq!(kinds, [Calm, Build, Drop, Outro], "{:?}", b.sections);
        assert_eq!(b.sections[0].from, b.beats[0]);
        assert_eq!(b.sections[3].to, 44.25);
        for w in b.sections.windows(2) {
            assert_eq!(w[0].to, w[1].from, "gap or overlap: {:?}", b.sections);
            let drop = w[1].kind == Drop && b.drops.contains(&w[1].from);
            assert!(b.is_bar_start(w[1].from) || drop, "{:?}", w[1]);
        }
        let near = |t: f64, want: f64| (t - want).abs() < 0.05;
        assert!(near(b.sections[1].from, 16.25), "{:?}", b.sections[1]);
        assert_eq!(b.sections[2].from, b.drops[0]);
        assert!(near(b.sections[3].from, 36.25), "{:?}", b.sections[3]);
        assert_eq!(b.section_at(30.0), Some(Drop));
        assert_eq!(b.section_at(2.0), Some(Calm));
    }

    #[test]
    fn a_pause_before_the_drop_keeps_the_build() {
        use SectionKind::*;
        // Silence over the last bar before the drop, or its second half.
        for from in [22.0, 23.0] {
            let mut s = edm();
            let at = |t: f64| ((0.25 + t) * RATE as f64) as usize;
            s[at(from)..at(24.0)].fill(0.0);
            let b = analyze(&s);
            let kinds: Vec<SectionKind> = b.sections.iter().map(|x| x.kind).collect();
            assert_eq!(
                kinds,
                [Calm, Build, Drop, Outro],
                "{from}: {:?}",
                b.sections
            );
            let build = b.sections[1].from;
            assert!((build - 16.25).abs() < 0.05, "{from}: {:?}", b.sections);
        }
    }

    /// Hats on every beat; a 440 + 660 Hz chord comes in at 10 s.
    fn chord_entry() -> Vec<f32> {
        let mut seed = 5;
        render(30.0, |t| {
            let k = (t - 0.25).rem_euclid(0.5);
            let hat = if t < 0.25 {
                0.0
            } else {
                0.15 * noise(&mut seed) * (-k * 45.0).exp()
            };
            let fade = ((t - 10.0) / 0.02).clamp(0.0, 1.0);
            hat + 0.25 * fade * ((TAU * 440.0 * t).sin() + (TAU * 660.0 * t).sin())
        })
    }

    #[test]
    fn louder_music_without_bass_is_no_drop() {
        let b = analyze(&chord_entry());
        assert!(!b.confident(), "drop_db {}", b.drop_db);
        assert!(b.drops.is_empty(), "{:?}", b.drops);
        assert!(!b.sections.is_empty());
        let calm = |s: &Section| matches!(s.kind, SectionKind::Calm | SectionKind::Outro);
        assert!(b.sections.iter().all(calm), "{:?}", b.sections);
    }

    #[test]
    fn onsets_sit_on_hits() {
        let b = analyze(&clicks(120.0, 10.0, 0.0));
        assert!(b.onsets.len() >= 15, "{:?}", b.onsets);
        for t in &b.onsets {
            let d = (t - 0.25).rem_euclid(0.5);
            assert!(d.min(0.5 - d) < 0.04, "onset {t} is off the clicks");
        }
    }

    #[test]
    fn cuts_land_on_the_frame_at_or_before_the_beat() {
        let beats: Vec<f64> = (0..400)
            .map(|i| crate::round(0.137 + i as f64 * 0.4687))
            .collect();
        for fps in [30.0, 29.97, 60.0] {
            for early in [0, 2] {
                for &b in &beats {
                    let c = cut_time(b, fps, early);
                    let f = c * fps;
                    assert!(
                        (f - f.round()).abs() < 1e-6,
                        "{c} is off the frames at {fps}"
                    );
                    let lead = b - c;
                    let max = f64::from(1 + early) / fps;
                    assert!(lead >= -1e-9 && lead < max, "{fps} fps: beat {b} cut {c}");
                }
            }
        }
        assert_eq!(cut_frame(0.01, 30.0, 2), 0, "never before frame 0");
        assert_eq!(cut_frame(0.1, 30.0, 0), 3, "a beat on a frame keeps it");
    }

    #[test]
    fn old_beats_json_still_loads() {
        let old = r#"{"bpm":120,"beats":[0.5,1],"downbeats":[0.5],"drops":[],"onsets":[]}"#;
        let b: Beats = serde_json::from_str(old).unwrap();
        assert!(b.sections.is_empty() && !b.confident());
        assert_eq!(b.first_beat(0.6, false), Some(1));
        assert_eq!(b.first_beat(0.6, true), None);
        let s = Section {
            kind: SectionKind::Build,
            from: 1.0,
            to: 2.0,
        };
        assert_eq!(serde_json::to_value(s).unwrap()["kind"], "build");
    }
}
