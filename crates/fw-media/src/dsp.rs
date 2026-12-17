//! Small DSP parts shared by the sound synth and the loudness meter.

use std::f64::consts::PI;

/// Filter shapes from the RBJ audio EQ cookbook.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Shape {
    LowPass,
    HighPass,
    /// Band-pass with 0 dB at the centre.
    BandPass,
}

/// Second-order IIR filter in direct form I (f64). The coefficients can be
/// changed between samples without clicks, so it can sweep.
#[derive(Debug, Clone, Copy)]
pub struct Biquad {
    b: [f64; 3],
    a: [f64; 2],
    x: [f64; 2],
    y: [f64; 2],
}

impl Biquad {
    /// From normalised coefficients (`a0` = 1).
    pub fn new(b: [f64; 3], a: [f64; 2]) -> Biquad {
        Biquad {
            b,
            a,
            x: [0.0; 2],
            y: [0.0; 2],
        }
    }

    /// RBJ cookbook filter at `freq` Hz with quality `q`.
    pub fn rbj(shape: Shape, freq: f64, q: f64, rate: f64) -> Biquad {
        let mut f = Biquad::new([1.0, 0.0, 0.0], [0.0, 0.0]);
        f.tune(shape, freq, q, rate);
        f
    }

    /// New shape, frequency or quality; the filter state is kept.
    pub fn tune(&mut self, shape: Shape, freq: f64, q: f64, rate: f64) {
        let w = 2.0 * PI * freq.clamp(5.0, rate * 0.49) / rate;
        let (sin, cos) = w.sin_cos();
        let alpha = sin / (2.0 * q.max(0.05));
        let a0 = 1.0 + alpha;
        let b = match shape {
            Shape::LowPass => [(1.0 - cos) / 2.0, 1.0 - cos, (1.0 - cos) / 2.0],
            Shape::HighPass => [(1.0 + cos) / 2.0, -(1.0 + cos), (1.0 + cos) / 2.0],
            Shape::BandPass => [alpha, 0.0, -alpha],
        };
        self.b = b.map(|v| v / a0);
        self.a = [-2.0 * cos / a0, (1.0 - alpha) / a0];
    }

    pub fn run(&mut self, x: f64) -> f64 {
        let y = self.b[0] * x + self.b[1] * self.x[0] + self.b[2] * self.x[1]
            - self.a[0] * self.y[0]
            - self.a[1] * self.y[1];
        self.x = [x, self.x[0]];
        self.y = [y, self.y[0]];
        y
    }
}

/// Small deterministic random numbers (xorshift64*), seeded through
/// splitmix64 so nearby seeds give unrelated streams.
#[derive(Debug, Clone)]
pub struct Rng(u64);

impl Rng {
    pub fn new(seed: u64) -> Rng {
        let mut z = seed.wrapping_add(0x9E37_79B9_7F4A_7C15);
        z = (z ^ (z >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
        Rng((z ^ (z >> 31)) | 1)
    }

    pub fn next_u64(&mut self) -> u64 {
        let mut x = self.0;
        x ^= x >> 12;
        x ^= x << 25;
        x ^= x >> 27;
        self.0 = x;
        x.wrapping_mul(0x2545_F491_4F6C_DD1D)
    }

    /// Uniform in [0, 1).
    pub fn unit(&mut self) -> f64 {
        (self.next_u64() >> 11) as f64 / (1u64 << 53) as f64
    }

    /// Uniform in [-1, 1): white noise.
    pub fn noise(&mut self) -> f64 {
        self.unit() * 2.0 - 1.0
    }

    /// Uniform in [lo, hi).
    pub fn range(&mut self, lo: f64, hi: f64) -> f64 {
        lo + (hi - lo) * self.unit()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Gain for a sine at `freq`, from the RMS after the filter settled.
    fn gain_at(shape: Shape, cutoff: f64, freq: f64) -> f64 {
        let rate = 48_000.0;
        let mut f = Biquad::rbj(shape, cutoff, std::f64::consts::FRAC_1_SQRT_2, rate);
        let n = 48_000;
        let mut energy = 0.0;
        for i in 0..n {
            let y = f.run((2.0 * PI * freq * i as f64 / rate).sin());
            if i >= n / 2 {
                energy += y * y;
            }
        }
        (2.0 * energy / (n / 2) as f64).sqrt()
    }

    #[test]
    fn filters_pass_and_stop() {
        assert!((gain_at(Shape::LowPass, 1000.0, 100.0) - 1.0).abs() < 0.02);
        assert!(gain_at(Shape::LowPass, 1000.0, 8000.0) < 0.03);
        assert!((gain_at(Shape::HighPass, 1000.0, 8000.0) - 1.0).abs() < 0.02);
        assert!(gain_at(Shape::HighPass, 1000.0, 100.0) < 0.02);
        assert!((gain_at(Shape::BandPass, 1000.0, 1000.0) - 1.0).abs() < 0.02);
    }

    #[test]
    fn random_numbers_repeat_per_seed() {
        let a: Vec<u64> = (0..4)
            .map({
                let mut r = Rng::new(7);
                move |_| r.next_u64()
            })
            .collect();
        let mut r = Rng::new(7);
        assert_eq!(a, (0..4).map(|_| r.next_u64()).collect::<Vec<_>>());
        assert_ne!(Rng::new(7).next_u64(), Rng::new(8).next_u64());
        let mut r = Rng::new(1);
        let mean = (0..10_000).map(|_| r.noise()).sum::<f64>() / 10_000.0;
        assert!(mean.abs() < 0.05);
    }
}
