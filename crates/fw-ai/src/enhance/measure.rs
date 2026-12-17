//! Picture measures on one decoded frame (I420, BT.709, limited range).

/// One frame: luma `w` x `h`, chroma planes at half size each way.
pub struct Planes<'a> {
    pub w: usize,
    pub h: usize,
    pub y: &'a [u8],
    pub u: &'a [u8],
    pub v: &'a [u8],
}

impl<'a> Planes<'a> {
    /// Splits an I420 buffer; None when it is too short.
    pub fn i420(data: &'a [u8], w: usize, h: usize) -> Option<Planes<'a>> {
        let c = (w / 2) * (h / 2);
        let (y, rest) = data.split_at_checked(w * h)?;
        let (u, v) = rest.split_at_checked(c)?;
        Some(Planes {
            w,
            h,
            y,
            u,
            v: v.get(..c)?,
        })
    }
}

/// Middle value (upper middle for an even count); None when empty.
pub fn median(mut v: Vec<f64>) -> Option<f64> {
    if v.is_empty() {
        return None;
    }
    let mid = v.len() / 2;
    Some(*v.select_nth_unstable_by(mid, f64::total_cmp).1)
}

/// Response of the Immerkær noise operator at (x, y): about 0 on smooth
/// shading, standard deviation 6 s on white noise of sigma s.
fn noise_op(y: &[u8], w: usize, x: usize, row: usize) -> i32 {
    let p = |dx: usize, dy: usize| y[(row + dy - 1) * w + x + dx - 1] as i32;
    p(0, 0) + p(2, 0) + p(0, 2) + p(2, 2) - 2 * (p(1, 0) + p(0, 1) + p(2, 1) + p(1, 2))
        + 4 * p(1, 1)
}

/// Noise sigma in 8-bit luma steps: the median noise response of the
/// flattest 30 % of 16 x 16 blocks (median absolute value, so edges and
/// texture barely count). Blocks with clipped blacks or whites are left
/// out. None when there is no usable block.
pub fn noise_sigma(y: &[u8], w: usize, h: usize) -> Option<f64> {
    const B: usize = 16;
    let mut blocks = Vec::new();
    let mut r: Vec<f64> = Vec::with_capacity(B * B);
    let mut y0 = 1;
    while y0 + B < h {
        let mut x0 = 1;
        while x0 + B < w {
            r.clear();
            let mut clipped = 0;
            for row in y0..y0 + B {
                for x in x0..x0 + B {
                    let v = y[row * w + x];
                    clipped += usize::from(v <= 16 || v >= 235);
                    r.push(noise_op(y, w, x, row).unsigned_abs() as f64);
                }
            }
            if clipped <= B * B / 20 {
                blocks.extend(median(r.clone()));
            }
            x0 += B;
        }
        y0 += B;
    }
    blocks.sort_by(f64::total_cmp);
    let n = (blocks.len() * 3 / 10).max(8.min(blocks.len()));
    // MAD to sigma (1.4826), operator gain (6), and the bias of picking
    // the quietest blocks of pure noise (1.08).
    median(blocks[..n].to_vec()).map(|m| m * 1.4826 / 6.0 * 1.08)
}

/// Variance of the 4-neighbour Laplacian over the inner pixels.
fn laplace_var(p: &[f32], w: usize, h: usize) -> f64 {
    let (mut sum, mut sq, mut n) = (0.0f64, 0.0f64, 0.0f64);
    for row in 1..h.saturating_sub(1) {
        for x in 1..w - 1 {
            let i = row * w + x;
            let l = (p[i - 1] + p[i + 1] + p[i - w] + p[i + w] - 4.0 * p[i]) as f64;
            sum += l;
            sq += l * l;
            n += 1.0;
        }
    }
    if n == 0.0 {
        return 0.0;
    }
    (sq / n - (sum / n).powi(2)).max(0.0)
}

/// Sharpness: Laplacian energy of the finest detail relative to the next
/// coarser octave (a 2 x 2 average), with the share of noise `sigma`
/// taken out. Natural pictures carry about the same detail per octave, so
/// a sharp frame is near 1 and a soft one well below. None for a frame
/// without detail.
pub fn sharpness(y: &[u8], w: usize, h: usize, sigma: f64) -> Option<f64> {
    let fine: Vec<f32> = y.iter().map(|&v| v as f32).collect();
    let (hw, hh) = (w / 2, h / 2);
    let mut half = Vec::with_capacity(hw * hh);
    for row in 0..hh {
        for x in 0..hw {
            let i = 2 * row * w + 2 * x;
            half.push((fine[i] + fine[i + 1] + fine[i + w] + fine[i + w + 1]) * 0.25);
        }
    }
    // White noise adds 20 s^2 to the fine Laplacian, 5 s^2 after averaging.
    let s2 = sigma * sigma;
    let coarse = laplace_var(&half, hw, hh) - 5.0 * s2;
    if coarse < 4.0 {
        return None;
    }
    Some(((laplace_var(&fine, w, h) - 20.0 * s2).max(0.0) / coarse).sqrt())
}

/// Adds the luma values of a plane to a histogram.
pub fn histogram(y: &[u8], hist: &mut [u64; 256]) {
    for &v in y {
        hist[v as usize] += 1;
    }
}

/// Luma level (0 = black, 1 = white in limited range) below which `p` of
/// the pixels lie.
pub fn percentile(hist: &[u64; 256], p: f64) -> f64 {
    let total: u64 = hist.iter().sum();
    let target = ((p * total as f64).ceil() as u64).max(1);
    let mut acc = 0;
    let code = hist
        .iter()
        .position(|&n| {
            acc += n;
            acc >= target
        })
        .unwrap_or(255);
    (code as f64 - 16.0) / 219.0
}

/// sRGB-style transfer to linear light (as the `levels` plugin uses).
pub fn to_linear(c: f64) -> f64 {
    let c = c.clamp(0.0, 1.0);
    if c <= 0.04045 {
        c / 12.92
    } else {
        ((c + 0.055) / 1.055).powf(2.4)
    }
}

/// Colour sums over frames, for grey-world white balance and saturation.
#[derive(Debug, Default, Clone)]
pub struct ColorSums {
    /// Linear R, G, B of near-neutral mid-tones.
    grey: [f64; 3],
    greys: u64,
    chroma: f64,
    mids: u64,
    all: u64,
}

impl ColorSums {
    /// Adds one frame, one sample per chroma pixel. Mid-tones are luma
    /// 0.15..0.85; near-neutral means chroma under 0.15, so strongly
    /// coloured objects do not pull the white balance.
    pub fn add(&mut self, p: &Planes) {
        let cw = p.w / 2;
        for (i, (&u, &v)) in p.u.iter().zip(p.v).enumerate() {
            let (cx, cy) = (i % cw, i / cw);
            let at = |dx, dy| p.y[(2 * cy + dy) * p.w + 2 * cx + dx] as f64;
            let luma = (at(0, 0) + at(1, 0) + at(0, 1) + at(1, 1)) / 4.0;
            let y = (luma - 16.0) / 219.0;
            self.all += 1;
            if !(0.15..0.85).contains(&y) {
                continue;
            }
            let (pb, pr) = ((u as f64 - 128.0) / 224.0, (v as f64 - 128.0) / 224.0);
            let c = pb.hypot(pr);
            self.mids += 1;
            self.chroma += c;
            if c < 0.15 {
                let rgb = [
                    y + 1.5748 * pr,
                    y - 0.18733 * pb - 0.46812 * pr,
                    y + 1.8556 * pb,
                ];
                for (s, x) in self.grey.iter_mut().zip(rgb) {
                    *s += to_linear(x);
                }
                self.greys += 1;
            }
        }
    }

    /// Gains (r, g, b) that make the near-neutral mid-tones grey at the
    /// same luminance; 1, 1, 1 when under 1 % of the picture qualifies.
    pub fn gains(&self) -> [f64; 3] {
        if self.greys == 0 || self.greys * 100 < self.all {
            return [1.0; 3];
        }
        let m = self.grey.map(|s| s / self.greys as f64);
        let lum = 0.2126 * m[0] + 0.7152 * m[1] + 0.0722 * m[2];
        m.map(|c| if c > 1e-6 { lum / c } else { 1.0 })
    }

    /// Mean chroma of the mid-tones (0 = grey, about 0.05..0.1 for
    /// everyday footage).
    pub fn saturation(&self) -> f64 {
        if self.mids == 0 {
            return 0.0;
        }
        self.chroma / self.mids as f64
    }
}

/// Marks flat runs (at least 6 equal values) that step by 1 or 2 codes
/// into the next flat run: the contour lines of 8-bit banding.
fn mark_runs(get: impl Fn(usize) -> u8, n: usize, mut mark: impl FnMut(usize)) {
    const RUN: usize = 6;
    let mut runs: Vec<(usize, usize, u8)> = Vec::new();
    let mut start = 0;
    for i in 1..=n {
        if i == n || get(i) != get(start) {
            runs.push((start, i - start, get(start)));
            start = i;
        }
    }
    for pair in runs.windows(2) {
        let [(a, al, av), (b, bl, bv)] = [pair[0], pair[1]];
        if al >= RUN && bl >= RUN && (1..=2).contains(&av.abs_diff(bv)) {
            (a..a + al).chain(b..b + bl).for_each(&mut mark);
        }
    }
}

/// Share of the picture (0..1) in smooth gradients with visible 8-bit
/// steps, along rows and columns. Grain hides banding, so noisy footage
/// scores near 0.
pub fn banding(y: &[u8], w: usize, h: usize) -> f64 {
    if w == 0 || h == 0 {
        return 0.0;
    }
    let mut mask = vec![false; w * h];
    for row in 0..h {
        mark_runs(|i| y[row * w + i], w, |i| mask[row * w + i] = true);
    }
    for col in 0..w {
        mark_runs(|i| y[i * w + col], h, |i| mask[i * w + col] = true);
    }
    mask.iter().filter(|&&m| m).count() as f64 / (w * h) as f64
}

#[cfg(test)]
pub mod tests {
    use super::*;

    /// Deterministic pseudo random numbers in 0..1.
    pub struct Rng(pub u64);

    impl Rng {
        pub fn next(&mut self) -> f64 {
            self.0 = self
                .0
                .wrapping_mul(6364136223846793005)
                .wrapping_add(1442695040888963407);
            ((self.0 >> 11) as f64 + 0.5) / (1u64 << 53) as f64
        }

        /// Standard normal sample (Box-Muller).
        pub fn gauss(&mut self) -> f64 {
            let (a, b) = (self.next(), self.next());
            (-2.0 * a.ln()).sqrt() * (std::f64::consts::TAU * b).cos()
        }
    }

    /// A 320 x 180 test picture: soft shading, a few hard-edged boxes and
    /// fine texture in one corner, as f64 luma codes.
    pub fn scene() -> (Vec<f64>, usize, usize) {
        let (w, h) = (320, 180);
        let mut p = vec![0.0; w * h];
        for row in 0..h {
            for x in 0..w {
                let mut v = 60.0 + 80.0 * x as f64 / w as f64 + 20.0 * (row as f64 / 40.0).sin();
                if (100..160).contains(&x) && (40..120).contains(&row) {
                    v = 200.0;
                }
                if (220..300).contains(&x) && (20..60).contains(&row) {
                    v = 40.0;
                }
                if x < 60 && row > 120 {
                    v += 30.0 * ((x * 7 + row * 3) % 5) as f64 / 4.0;
                }
                p[row * w + x] = v;
            }
        }
        (p, w, h)
    }

    pub fn to_u8(p: &[f64]) -> Vec<u8> {
        p.iter()
            .map(|v| v.round().clamp(0.0, 255.0) as u8)
            .collect()
    }

    /// 3 x 3 box blur, edges clamped.
    pub fn blur(p: &[f64], w: usize, h: usize) -> Vec<f64> {
        let at = |x: isize, y: isize| {
            p[y.clamp(0, h as isize - 1) as usize * w + x.clamp(0, w as isize - 1) as usize]
        };
        let mut out = vec![0.0; w * h];
        for y in 0..h as isize {
            for x in 0..w as isize {
                let mut s = 0.0;
                for dy in -1..=1 {
                    for dx in -1..=1 {
                        s += at(x + dx, y + dy);
                    }
                }
                out[y as usize * w + x as usize] = s / 9.0;
            }
        }
        out
    }

    #[test]
    fn noise_within_20_percent() {
        let (clean, w, h) = scene();
        for sigma in [2.0, 4.0, 8.0] {
            let mut rng = Rng(7);
            let noisy: Vec<f64> = clean.iter().map(|v| v + sigma * rng.gauss()).collect();
            let est = noise_sigma(&to_u8(&noisy), w, h).unwrap();
            assert!(
                (est / sigma - 1.0).abs() < 0.2,
                "sigma {sigma}: estimated {est:.2}"
            );
        }
        let est = noise_sigma(&to_u8(&clean), w, h).unwrap();
        assert!(est < 0.8, "clean picture measured {est:.2}");
    }

    #[test]
    fn sharpness_drops_after_blur() {
        let (clean, w, h) = scene();
        let mut rng = Rng(3);
        // Detail at every scale, like a real picture.
        let detailed: Vec<f64> = clean.iter().map(|v| v + 6.0 * rng.gauss()).collect();
        let sharp = sharpness(&to_u8(&detailed), w, h, 0.0).unwrap();
        let soft_pic = blur(&blur(&detailed, w, h), w, h);
        let soft = sharpness(&to_u8(&soft_pic), w, h, 0.0).unwrap();
        assert!(soft < sharp * 0.5, "sharp {sharp:.3}, blurred {soft:.3}");
        assert!(sharpness(&[128; 64 * 64], 64, 64, 0.0).is_none());
    }

    #[test]
    fn exposure_percentiles() {
        let mut hist = [0u64; 256];
        let y: Vec<u8> = (0..1000).map(|i| (16 + i * 219 / 999) as u8).collect();
        histogram(&y, &mut hist);
        assert!(percentile(&hist, 0.005).abs() < 0.01);
        assert!((percentile(&hist, 0.5) - 0.5).abs() < 0.01);
        assert!((percentile(&hist, 0.995) - 1.0).abs() < 0.01);
    }

    /// An I420 frame of one colour given as R'G'B' 0..1.
    fn solid(rgb: [f64; 3], w: usize, h: usize) -> Vec<u8> {
        let [r, g, b] = rgb;
        let y = 0.2126 * r + 0.7152 * g + 0.0722 * b;
        let (pb, pr) = ((b - y) / 1.8556, (r - y) / 1.5748);
        let mut d = vec![(16.0 + 219.0 * y).round() as u8; w * h];
        d.extend(vec![(128.0 + 224.0 * pb).round() as u8; w * h / 4]);
        d.extend(vec![(128.0 + 224.0 * pr).round() as u8; w * h / 4]);
        d
    }

    #[test]
    fn grey_world_finds_a_cast() {
        let (w, h) = (64, 32);
        let mut sums = ColorSums::default();
        // A warm grey: red up, blue down.
        let warm = solid([0.55, 0.5, 0.44], w, h);
        sums.add(&Planes::i420(&warm, w, h).unwrap());
        let g = sums.gains();
        assert!(g[0] < 0.95 && g[2] > 1.05, "gains {g:?}");
        let mut neutral = ColorSums::default();
        let grey = solid([0.5; 3], w, h);
        neutral.add(&Planes::i420(&grey, w, h).unwrap());
        assert!(neutral.gains().iter().all(|g| (g - 1.0).abs() < 0.02));
        assert!(neutral.saturation() < 0.01 && sums.saturation() > 0.02);
    }

    #[test]
    fn banding_on_steps_not_on_grain() {
        let (w, h) = (200, 100);
        // A slow gradient: each code value is a 10 px wide band.
        let steps: Vec<f64> = (0..w * h).map(|i| 60.0 + ((i % w) / 10) as f64).collect();
        assert!(banding(&to_u8(&steps), w, h) > 0.9);
        let mut rng = Rng(5);
        let grainy: Vec<f64> = steps.iter().map(|v| v + 2.0 * rng.gauss()).collect();
        assert!(banding(&to_u8(&grainy), w, h) < 0.05);
        // A hard edge between two flat areas is not banding.
        let edge: Vec<f64> = (0..w * h)
            .map(|i| if i % w < 100 { 40.0 } else { 200.0 })
            .collect();
        assert_eq!(banding(&to_u8(&edge), w, h), 0.0);
    }
}
