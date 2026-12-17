//! Audio measures on mono samples: noise floor, loudness, mains hum and a
//! speech guess.

use rustfft::{FftPlanner, num_complex::Complex};

/// Level in dBFS of each 50 ms window (-120 for digital silence).
pub fn window_levels(s: &[f32], rate: u32) -> Vec<f64> {
    let n = (rate as usize / 20).max(1);
    s.chunks_exact(n)
        .map(|c| {
            let ms = c.iter().map(|&v| (v as f64).powi(2)).sum::<f64>() / n as f64;
            (10.0 * ms.max(1e-12).log10()).max(-120.0)
        })
        .collect()
}

/// The level below which `p` (0..1) of the windows lie.
pub fn level_at(levels: &[f64], p: f64) -> f64 {
    if levels.is_empty() {
        return -120.0;
    }
    let mut v = levels.to_vec();
    v.sort_by(f64::total_cmp);
    v[((p * (v.len() - 1) as f64).round() as usize).min(v.len() - 1)]
}

/// One biquad section (direct form I).
struct Biquad {
    b: [f64; 3],
    a: [f64; 2],
    x: [f64; 2],
    y: [f64; 2],
}

impl Biquad {
    fn new(b: [f64; 3], a: [f64; 2]) -> Biquad {
        Biquad {
            b,
            a,
            x: [0.0; 2],
            y: [0.0; 2],
        }
    }

    fn run(&mut self, x: f64) -> f64 {
        let y = self.b[0] * x + self.b[1] * self.x[0] + self.b[2] * self.x[1]
            - self.a[0] * self.y[0]
            - self.a[1] * self.y[1];
        self.x = [x, self.x[0]];
        self.y = [y, self.y[0]];
        y
    }
}

/// The BS.1770 K-weighting filters for any sample rate (the formulas of
/// libebur128): a high shelf for the head, then a high-pass.
fn k_weighting(rate: u32) -> [Biquad; 2] {
    let pi_over = std::f64::consts::PI / rate as f64;
    let (f0, gain, q) = (1681.974450955533, 3.999843853973347, 0.7071752369554196);
    let k = (pi_over * f0).tan();
    let vh = 10f64.powf(gain / 20.0);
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
    let k = (pi_over * f0).tan();
    let a0 = 1.0 + k / q + k * k;
    let high = Biquad::new(
        [1.0, -2.0, 1.0],
        [2.0 * (k * k - 1.0) / a0, (1.0 - k / q + k * k) / a0],
    );
    [shelf, high]
}

/// Integrated loudness in LUFS (BS.1770: K-weighted 400 ms blocks with 75 %
/// overlap, gated at -70 LUFS and 10 LU below the ungated mean). None for
/// silence or audio under 0.4 s.
pub fn loudness(s: &[f32], rate: u32) -> Option<f64> {
    let [mut shelf, mut high] = k_weighting(rate);
    let k: Vec<f64> = s.iter().map(|&v| high.run(shelf.run(v as f64))).collect();
    let (block, hop) = (rate as usize * 2 / 5, rate as usize / 10);
    if k.len() < block || hop == 0 {
        return None;
    }
    let power: Vec<f64> = (0..=(k.len() - block) / hop)
        .map(|j| {
            k[j * hop..j * hop + block]
                .iter()
                .map(|v| v * v)
                .sum::<f64>()
                / block as f64
        })
        .collect();
    let lufs = |z: f64| -0.691 + 10.0 * z.log10();
    let mean = |gate: f64| {
        let kept: Vec<f64> = power.iter().copied().filter(|&z| lufs(z) > gate).collect();
        (!kept.is_empty()).then(|| kept.iter().sum::<f64>() / kept.len() as f64)
    };
    let relative = lufs(mean(-70.0)?) - 10.0;
    mean(relative.max(-70.0)).map(lufs)
}

/// Power spectrum by Welch's method (Hann windows of `n` samples, 50 %
/// overlap): `n / 2 + 1` bins of `rate / n` Hz.
pub fn spectrum(s: &[f32], n: usize) -> Vec<f64> {
    let mut psd = vec![0.0; n / 2 + 1];
    if s.len() < n || n < 2 {
        return psd;
    }
    let fft = FftPlanner::new().plan_fft_forward(n);
    let tau = std::f64::consts::TAU;
    let window: Vec<f64> = (0..n)
        .map(|i| 0.5 - 0.5 * (tau * i as f64 / n as f64).cos())
        .collect();
    let mut buf = vec![Complex::<f32>::default(); n];
    let mut segments = 0;
    for start in (0..=s.len() - n).step_by(n / 2) {
        for (b, (x, w)) in buf.iter_mut().zip(s[start..start + n].iter().zip(&window)) {
            *b = Complex::new(*x * *w as f32, 0.0);
        }
        fft.process(&mut buf);
        for (p, c) in psd.iter_mut().zip(&buf) {
            *p += c.norm_sqr() as f64;
        }
        segments += 1;
    }
    psd.iter_mut().for_each(|p| *p /= segments as f64);
    psd
}

/// Mains hum: the harmonics of 50 or 60 Hz (up to the 4th) whose peak
/// stands at least 10 dB over the spectrum 4..12 Hz to each side. Hum
/// needs two such harmonics; otherwise the list is empty.
pub fn hum(psd: &[f64], rate: u32) -> Vec<f64> {
    if psd.len() < 2 {
        return Vec::new();
    }
    let hz = rate as f64 / ((psd.len() - 1) * 2) as f64;
    let bin = |f: f64| ((f / hz).round() as usize).min(psd.len() - 1);
    let ratio = |f: f64| {
        let peak = psd[bin(f - 1.5)..=bin(f + 1.5)]
            .iter()
            .copied()
            .fold(0.0, f64::max);
        let around: Vec<f64> = (bin(f - 12.0)..=bin(f - 4.0))
            .chain(bin(f + 4.0)..=bin(f + 12.0))
            .map(|i| psd[i])
            .collect();
        let floor = super::measure::median(around).unwrap_or(0.0).max(1e-20);
        10.0 * (peak.max(1e-20) / floor).log10()
    };
    let mut best: (Vec<f64>, f64) = (Vec::new(), 0.0);
    for base in [50.0, 60.0] {
        let found: Vec<(f64, f64)> = (1..=4)
            .map(|k| (base * k as f64, ratio(base * k as f64)))
            .filter(|&(_, db)| db >= 10.0)
            .collect();
        let score: f64 = found.iter().map(|f| f.1).sum();
        if found.len() >= 2 && (found.len(), score) > (best.0.len(), best.1) {
            best = (found.iter().map(|f| f.0).collect(), score);
        }
    }
    best.0
}

/// Speech guess: frequent pauses (at least 15 % of the 50 ms windows 15 dB
/// under the loud ones) and most energy between 150 Hz and 4 kHz.
pub fn speech(levels: &[f64], psd: &[f64], rate: u32) -> bool {
    if levels.is_empty() || psd.len() < 2 {
        return false;
    }
    let loud = level_at(levels, 0.9);
    let pauses = levels.iter().filter(|&&l| l < loud - 15.0).count() as f64 / levels.len() as f64;
    let hz = rate as f64 / ((psd.len() - 1) * 2) as f64;
    let band = |lo: f64, hi: f64| {
        psd.iter()
            .enumerate()
            .filter(|(i, _)| (lo..hi).contains(&(*i as f64 * hz)))
            .map(|(_, p)| p)
            .sum::<f64>()
    };
    let total = band(20.0, f64::MAX);
    pauses >= 0.15 && total > 0.0 && band(150.0, 4000.0) / total >= 0.5
}

#[cfg(test)]
mod tests {
    use super::super::measure::tests::Rng;
    use super::*;

    const RATE: u32 = 16_000;

    fn tone(hz: f64, amp: f64, secs: f64) -> Vec<f32> {
        let n = (secs * RATE as f64) as usize;
        (0..n)
            .map(|i| (amp * (std::f64::consts::TAU * hz * i as f64 / RATE as f64).sin()) as f32)
            .collect()
    }

    #[test]
    fn loudness_of_a_sine() {
        // BS.1770: a 997 Hz sine at -20 dBFS peak reads about -23 LUFS
        // (-20 - 3.01 for the RMS, + 0.0 K-weighting near 1 kHz).
        let s = tone(997.0, 0.1, 5.0);
        let l = loudness(&s, RATE).unwrap();
        assert!((l - (-23.0)).abs() < 0.3, "loudness {l:.2}");
        assert!(loudness(&vec![0.0; 16_000], RATE).is_none());
    }

    #[test]
    fn floor_and_hum() {
        let mut rng = Rng(9);
        // Noise at about -50 dBFS with 50 Hz hum and its 3rd harmonic.
        let s: Vec<f32> = tone(50.0, 0.02, 6.0)
            .iter()
            .zip(tone(150.0, 0.01, 6.0))
            .map(|(a, b)| a + b + (0.003 * rng.gauss()) as f32)
            .collect();
        let floor = level_at(&window_levels(&s, RATE), 0.1);
        assert!(floor > -40.0 && floor < -30.0, "floor {floor:.1}");
        assert_eq!(hum(&spectrum(&s, 16384), RATE), [50.0, 150.0]);
        let clean: Vec<f32> = (0..96_000).map(|_| (0.01 * rng.gauss()) as f32).collect();
        assert!(hum(&spectrum(&clean, 16384), RATE).is_empty());
    }

    #[test]
    fn speech_needs_pauses() {
        // 300 Hz "words" of 0.3 s with 0.2 s gaps, then a steady tone.
        let words: Vec<f32> = tone(300.0, 0.2, 6.0)
            .iter()
            .enumerate()
            .map(|(i, v)| if (i / 1600) % 5 < 3 { *v } else { v * 0.001 })
            .collect();
        let check = |s: &[f32]| speech(&window_levels(s, RATE), &spectrum(s, 4096), RATE);
        assert!(check(&words));
        assert!(!check(&tone(300.0, 0.2, 6.0)));
    }
}
