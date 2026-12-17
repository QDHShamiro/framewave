//! Camera shake: the shift between frames by phase correlation, then the
//! jitter left once the smooth camera path is taken out.

use std::sync::Arc;

use rustfft::{Fft, FftPlanner, num_complex::Complex};

/// Phase correlation on square `n` x `n` luma crops.
pub struct Correlator {
    n: usize,
    fwd: Arc<dyn Fft<f32>>,
    inv: Arc<dyn Fft<f32>>,
    window: Vec<f32>,
    scratch: Vec<Complex<f32>>,
}

impl Correlator {
    /// `n` must be a power of two.
    pub fn new(n: usize) -> Correlator {
        let mut planner = FftPlanner::new();
        let (fwd, inv) = (planner.plan_fft_forward(n), planner.plan_fft_inverse(n));
        let len = fwd
            .get_inplace_scratch_len()
            .max(inv.get_inplace_scratch_len());
        let tau = std::f32::consts::TAU;
        Correlator {
            n,
            fwd,
            inv,
            window: (0..n)
                .map(|i| 0.5 - 0.5 * (tau * i as f32 / n as f32).cos())
                .collect(),
            scratch: vec![Complex::default(); len],
        }
    }

    /// Spectrum of the centre crop of a `w` x `h` luma plane, mean removed
    /// and Hann-windowed so the crop borders do not correlate.
    pub fn spectrum(&mut self, y: &[u8], w: usize, h: usize) -> Vec<Complex<f32>> {
        let n = self.n;
        let (x0, y0) = ((w - n) / 2, (h - n) / 2);
        let mean = (0..n)
            .flat_map(|r| &y[(y0 + r) * w + x0..(y0 + r) * w + x0 + n])
            .map(|&v| v as f32)
            .sum::<f32>()
            / (n * n) as f32;
        let mut d: Vec<Complex<f32>> = (0..n * n)
            .map(|i| {
                let (r, c) = (i / n, i % n);
                let v = y[(y0 + r) * w + x0 + c] as f32 - mean;
                Complex::new(v * self.window[r] * self.window[c], 0.0)
            })
            .collect();
        self.fft2(&mut d, false);
        d
    }

    /// How far the picture moved from `a` to `b` in px (x right, y down)
    /// and the strength of the match, 0..1 (1 = the same picture moved).
    pub fn shift(&mut self, a: &[Complex<f32>], b: &[Complex<f32>]) -> (f64, f64, f64) {
        let n = self.n;
        let mut d: Vec<Complex<f32>> = a
            .iter()
            .zip(b)
            .map(|(x, y)| {
                let c = x * y.conj();
                let m = c.norm();
                if m > 1e-12 { c / m } else { Complex::default() }
            })
            .collect();
        self.fft2(&mut d, true);
        let (peak, value) = d
            .iter()
            .enumerate()
            .max_by(|p, q| p.1.re.total_cmp(&q.1.re))
            .map_or((0, 0.0), |(i, c)| (i, c.re));
        let (px, py) = (peak % n, peak / n);
        let at = |x: usize, y: usize| d[(y % n) * n + x % n].re as f64;
        let sub = |l: f64, c: f64, r: f64| {
            let den = l - 2.0 * c + r;
            if den < 0.0 { 0.5 * (l - r) / den } else { 0.0 }
        };
        let c = value as f64;
        let fx = px as f64 + sub(at(px + n - 1, py), c, at(px + 1, py));
        let fy = py as f64 + sub(at(px, py + n - 1), c, at(px, py + 1));
        // The peak sits at minus the motion, modulo n.
        let wrap = |v: f64| if v > n as f64 / 2.0 { v - n as f64 } else { v };
        (-wrap(fx), -wrap(fy), (c / (n * n) as f64).clamp(0.0, 1.0))
    }

    /// 2D FFT in place: rows, then columns through a transpose.
    fn fft2(&mut self, d: &mut [Complex<f32>], inverse: bool) {
        let f = if inverse { &self.inv } else { &self.fwd };
        f.process_with_scratch(d, &mut self.scratch);
        transpose(d, self.n);
        f.process_with_scratch(d, &mut self.scratch);
        transpose(d, self.n);
    }
}

fn transpose(d: &mut [Complex<f32>], n: usize) {
    for r in 0..n {
        for c in r + 1..n {
            d.swap(r * n + c, c * n + r);
        }
    }
}

/// Largest power of two crop that fits a `w` x `h` plane, at most 256.
pub fn crop_size(w: usize, h: usize) -> usize {
    let m = w.min(h).min(256);
    if m < 2 { 0 } else { 1 << m.ilog2() }
}

/// Least-squares line through `pts` (x, y), evaluated at `x`.
fn line_at(pts: &[(f64, f64)], x: f64) -> f64 {
    let n = pts.len() as f64;
    let (sx, sy) = pts.iter().fold((0.0, 0.0), |(a, b), (x, y)| (a + x, b + y));
    let (mx, my) = (sx / n, sy / n);
    let (mut sxy, mut sxx) = (0.0, 0.0);
    for (px, py) in pts {
        sxy += (px - mx) * (py - my);
        sxx += (px - mx) * (px - mx);
    }
    if sxx == 0.0 {
        my
    } else {
        my + sxy / sxx * (x - mx)
    }
}

/// RMS distance (px) between a camera path and a local straight-line fit
/// over +-`half` samples: the shake left once intended moves (pans, slow
/// pushes) are taken out.
pub fn jitter(path: &[(f64, f64)], half: usize) -> f64 {
    let n = path.len();
    if n < 3 {
        return 0.0;
    }
    let mut sum = 0.0;
    for k in 0..n {
        let span = k.saturating_sub(half)..(k + half + 1).min(n);
        let axis = |sel: fn(&(f64, f64)) -> f64| {
            let pts: Vec<(f64, f64)> = span.clone().map(|i| (i as f64, sel(&path[i]))).collect();
            sel(&path[k]) - line_at(&pts, k as f64)
        };
        let (ex, ey) = (axis(|p| p.0), axis(|p| p.1));
        sum += ex * ex + ey * ey;
    }
    (sum / n as f64).sqrt()
}

#[cfg(test)]
mod tests {
    use super::super::measure::tests::{Rng, blur, to_u8};
    use super::*;

    /// A textured 320 x 240 plane, sampled with bilinear filtering so it
    /// can move by fractions of a pixel.
    fn texture() -> impl Fn(f64, f64) -> f64 {
        let (w, h) = (400usize, 320usize);
        let mut rng = Rng(11);
        let raw: Vec<f64> = (0..w * h).map(|_| 40.0 + 160.0 * rng.next()).collect();
        let tex = blur(&blur(&raw, w, h), w, h);
        move |x: f64, y: f64| {
            let (x0, y0) = (x.floor() as usize, y.floor() as usize);
            let (fx, fy) = (x - x0 as f64, y - y0 as f64);
            let p = |dx, dy| tex[(y0 + dy) * w + x0 + dx];
            (p(0, 0) * (1.0 - fx) + p(1, 0) * fx) * (1.0 - fy)
                + (p(0, 1) * (1.0 - fx) + p(1, 1) * fx) * fy
        }
    }

    /// A 320 x 240 view of the texture with its corner at (ox, oy).
    fn view(tex: &impl Fn(f64, f64) -> f64, ox: f64, oy: f64) -> Vec<u8> {
        let p: Vec<f64> = (0..320 * 240)
            .map(|i| tex(ox + (i % 320) as f64, oy + (i / 320) as f64))
            .collect();
        to_u8(&p)
    }

    #[test]
    fn finds_the_shift() {
        let tex = texture();
        let mut c = Correlator::new(crop_size(320, 240));
        let a = c.spectrum(&view(&tex, 30.0, 30.0), 320, 240);
        // The camera moves left/up, so the picture moves right/down.
        for (dx, dy) in [(3.0, -2.0), (1.5, 0.5), (-7.25, 4.0)] {
            let b = c.spectrum(&view(&tex, 30.0 - dx, 30.0 - dy), 320, 240);
            let (x, y, strength) = c.shift(&a, &b);
            assert!(
                (x - dx).abs() < 0.3 && (y - dy).abs() < 0.3,
                "moved ({dx}, {dy}), found ({x:.2}, {y:.2})"
            );
            assert!(strength > 0.1, "strength {strength}");
        }
    }

    #[test]
    fn jitter_ignores_pans() {
        let pan: Vec<(f64, f64)> = (0..31).map(|k| (2.0 * k as f64, -0.5 * k as f64)).collect();
        assert!(jitter(&pan, 5) < 1e-9);
        let mut rng = Rng(2);
        let shaky: Vec<(f64, f64)> = pan
            .iter()
            .map(|(x, y)| (x + 4.0 * (rng.next() - 0.5), y + 4.0 * (rng.next() - 0.5)))
            .collect();
        let j = jitter(&shaky, 5);
        assert!(j > 1.0 && j < 2.0, "jitter {j:.2}");
    }
}
