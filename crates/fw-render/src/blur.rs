//! Soft blur for CPU images: three box blurs in a row look like a gaussian
//! and cost O(pixels) at any radius, thanks to running sums.

/// Box radius for a blur that spreads about `radius` pixels (a gaussian
/// with sigma = radius / 2, like CSS shadows).
pub fn box_radius(radius: f32) -> usize {
    (radius.max(0.0) / 2.0).round() as usize
}

/// Blurs `buf`, `w`×`h` pixels of `ch` interleaved channels, with three
/// box passes of radius `r` each way. `tmp` is scratch space, kept so
/// repeated blurs do not allocate.
pub fn blur(buf: &mut [f32], tmp: &mut Vec<f32>, (w, h): (usize, usize), ch: usize, r: usize) {
    if r == 0 || w * h * ch == 0 {
        return;
    }
    tmp.clear();
    tmp.resize(buf.len(), 0.0);
    let mut sums = Vec::new();
    for _ in 0..3 {
        for y in 0..h {
            for c in 0..ch {
                let o = y * w * ch + c;
                box_line(&buf[o..], &mut tmp[o..], w, ch, r);
            }
        }
        box_rows(tmp, buf, &mut sums, w * ch, r);
    }
}

/// One box pass over `n` samples `stride` apart: each one becomes the mean
/// of the `2r + 1` around it, counting the outside as empty.
fn box_line(src: &[f32], dst: &mut [f32], n: usize, stride: usize, r: usize) {
    let k = 1.0 / (2 * r + 1) as f64;
    let mut sum: f64 = (0..r.min(n)).map(|i| src[i * stride] as f64).sum();
    for i in 0..n {
        if i + r < n {
            sum += src[(i + r) * stride] as f64;
        }
        dst[i * stride] = (sum * k) as f32;
        if i >= r {
            sum -= src[(i - r) * stride] as f64;
        }
    }
}

/// The same box pass down every column of `src`, rows of `row` samples,
/// done a row at a time with a running sum per column, which reads memory
/// in order. `sums` is scratch space.
fn box_rows(src: &[f32], dst: &mut [f32], sums: &mut Vec<f64>, row: usize, r: usize) {
    let k = 1.0 / (2 * r + 1) as f64;
    let n = src.len() / row;
    let line = |i: usize| &src[i * row..(i + 1) * row];
    sums.clear();
    sums.resize(row, 0.0);
    for i in 0..r.min(n) {
        sums.iter_mut()
            .zip(line(i))
            .for_each(|(s, &v)| *s += v as f64);
    }
    for i in 0..n {
        if i + r < n {
            sums.iter_mut()
                .zip(line(i + r))
                .for_each(|(s, &v)| *s += v as f64);
        }
        for (d, s) in dst[i * row..(i + 1) * row].iter_mut().zip(sums.iter()) {
            *d = (s * k) as f32;
        }
        if i >= r {
            sums.iter_mut()
                .zip(line(i - r))
                .for_each(|(s, &v)| *s -= v as f64);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn spreads_a_dot_evenly_and_keeps_its_weight() {
        let (w, h) = (41, 31);
        let mut img = vec![0f32; w * h];
        img[15 * w + 20] = 1.0;
        let mut tmp = Vec::new();
        blur(&mut img, &mut tmp, (w, h), 1, 3);
        let total: f32 = img.iter().sum();
        assert!((total - 1.0).abs() < 1e-4, "{total}");
        let at = |x: usize, y: usize| img[y * w + x];
        assert!(at(20, 15) < 0.1 && at(20, 15) > at(22, 15));
        assert!((at(17, 15) - at(23, 15)).abs() < 1e-6, "symmetric");
        assert!((at(20, 12) - at(23, 15)).abs() < 1e-6, "round");
        // Three passes of radius 3 reach 9 pixels, no further.
        assert!(at(29, 15) > 0.0 && at(30, 15).abs() < 1e-7);
    }

    #[test]
    fn blurs_each_channel_on_its_own() {
        let (w, h) = (9, 9);
        let mut img = vec![0f32; w * h * 2];
        img[(4 * w + 4) * 2 + 1] = 1.0;
        let mut tmp = Vec::new();
        blur(&mut img, &mut tmp, (w, h), 2, 0);
        assert_eq!(
            img.iter().filter(|v| **v != 0.0).count(),
            1,
            "radius 0 does nothing"
        );
        blur(&mut img, &mut tmp, (w, h), 2, 1);
        assert!(img.chunks(2).all(|p| p[0] == 0.0));
        assert!(img.chunks(2).filter(|p| p[1] > 0.0).count() > 9);
        assert_eq!(box_radius(12.0), 6);
        assert_eq!(box_radius(-3.0), 0);
    }

    #[test]
    fn row_pass_matches_the_column_pass_exactly() {
        let (w, h, ch) = (13, 11, 2);
        let src: Vec<f32> = (0..w * h * ch)
            .map(|i| ((i * 7919) % 101) as f32 / 100.0)
            .collect();
        for r in [1, 2, 5, 12] {
            let mut by_column = vec![0f32; src.len()];
            for o in 0..w * ch {
                box_line(&src[o..], &mut by_column[o..], h, w * ch, r);
            }
            let mut by_row = vec![0f32; src.len()];
            box_rows(&src, &mut by_row, &mut Vec::new(), w * ch, r);
            assert_eq!(by_row, by_column, "radius {r}");
        }
    }
}
