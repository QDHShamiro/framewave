//! What lies under the letters: glow, drop shadow and the background box.

use fw_core::{TextStyle, parse_color};

use crate::blur::{blur, box_radius};

/// Largest shadow offset, shadow blur and glow radius used, in canvas
/// pixels, so a typo cannot build a giant image.
const FX_MAX: f64 = 200.0;

/// Drop shadow and glow in image pixels: colour, box blur radius, then the
/// shadow's offset or the glow's strength.
pub(super) struct Fx {
    shadow: Option<([f32; 4], usize, (i64, i64))>,
    glow: Option<([f32; 4], usize, f32)>,
}

impl Fx {
    /// The shadow and glow of `style` at `scale` image pixels per canvas
    /// pixel. A bad colour leaves its effect out (validate reports it).
    pub(super) fn new(style: &TextStyle, scale: f32) -> Fx {
        let radius = |v: f64| box_radius(v.clamp(0.0, FX_MAX) as f32 * scale);
        let offset = |v: f64| (v.clamp(-FX_MAX, FX_MAX) as f32 * scale).round() as i64;
        let shadow = style.shadow.as_ref().and_then(|s| {
            let col = parse_color(&s.color)?;
            Some((col, radius(s.blur), (offset(s.x), offset(s.y))))
        });
        let glow = style.glow.as_ref().and_then(|g| {
            let col = parse_color(&g.color)?;
            Some((col, radius(g.radius), g.strength.max(0.0) as f32))
        });
        Fx { shadow, glow }
    }

    /// How far past the letters the effects reach, in pixels.
    pub(super) fn room(&self) -> f32 {
        let shadow = self.shadow.map_or(0, |(_, r, (x, y))| {
            3 * r + x.unsigned_abs().max(y.unsigned_abs()) as usize + 1
        });
        let glow = self.glow.map_or(0, |(_, r, _)| 3 * r + 1);
        shadow.max(glow) as f32
    }

    /// Lays the glow, then the shadow below it, under the letters in
    /// `rgba` (premultiplied, `w`×`h`). `tmp` is blur scratch space.
    pub(super) fn draw(&self, rgba: &mut [f32], (w, h): (usize, usize), tmp: &mut Vec<f32>) {
        if self.shadow.is_none() && self.glow.is_none() {
            return;
        }
        let letters: Vec<f32> = rgba.chunks(4).map(|p| p[3]).collect();
        let mut cov = letters.clone();
        if let Some((col, r, strength)) = self.glow {
            blur(&mut cov, tmp, (w, h), 1, r);
            under(rgba, &cov, col, strength);
        }
        if let Some((col, r, offset)) = self.shadow {
            shift(&letters, &mut cov, w, offset);
            blur(&mut cov, tmp, (w, h), 1, r);
            under(rgba, &cov, col, 1.0);
        }
    }
}

/// Lays `col` under the image wherever `cov` × `strength` (at most 1)
/// covers it.
fn under(rgba: &mut [f32], cov: &[f32], col: [f32; 4], strength: f32) {
    let col = [col[0] * col[3], col[1] * col[3], col[2] * col[3], col[3]];
    for (p, &c) in rgba.chunks_mut(4).zip(cov) {
        let k = (c * strength).min(1.0) * (1.0 - p[3]);
        for (v, c) in p.iter_mut().zip(col) {
            *v += c * k;
        }
    }
}

/// `dst` = `src` (`w` wide) moved by `(dx, dy)` pixels.
fn shift(src: &[f32], dst: &mut [f32], w: usize, (dx, dy): (i64, i64)) {
    dst.fill(0.0);
    let (w, h) = (w as i64, (src.len() / w.max(1)) as i64);
    for y in dy.max(0)..(h + dy).min(h) {
        for x in dx.max(0)..(w + dx).min(w) {
            dst[(y * w + x) as usize] = src[((y - dy) * w + x - dx) as usize];
        }
    }
}

/// Lays a box with round corners (radius `r`) from (x0, y0) to (x1, y1)
/// under the image.
pub(super) fn draw_box(
    rgba: &mut [f32],
    (w, h): (usize, usize),
    bg: [f32; 4],
    [x0, y0, x1, y1]: [f32; 4],
    r: f32,
) {
    for y in 0..h {
        for x in 0..w {
            let (fx, fy) = (x as f32 + 0.5, y as f32 + 0.5);
            let qx = (x0 + r - fx).max(fx - (x1 - r)).max(0.0);
            let qy = (y0 + r - fy).max(fy - (y1 - r)).max(0.0);
            let inside_box = fx > x0 - 1.0 && fx < x1 + 1.0 && fy > y0 - 1.0 && fy < y1 + 1.0;
            if !inside_box {
                continue;
            }
            let d = (qx * qx + qy * qy).sqrt() - r;
            let edge = (fx - x0).min(x1 - fx).min(fy - y0).min(y1 - fy);
            let ba = (0.5 - d).clamp(0.0, 1.0).min((edge + 0.5).clamp(0.0, 1.0)) * bg[3];
            let i = y * w + x;
            let top_a = rgba[i * 4 + 3];
            for k in 0..3 {
                rgba[i * 4 + k] += bg[k] * ba * (1.0 - top_a);
            }
            rgba[i * 4 + 3] = top_a + ba * (1.0 - top_a);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn shift_moves_and_drops_what_falls_off() {
        let src: Vec<f32> = (0..12).map(|v| v as f32).collect();
        let mut dst = vec![9.0; 12];
        shift(&src, &mut dst, 4, (1, 2));
        assert_eq!(&dst[..8], &[0.0; 8]);
        assert_eq!(&dst[8..], &[0.0, 0.0, 1.0, 2.0]);
        shift(&src, &mut dst, 4, (-1, -1));
        assert_eq!(&dst[..4], &[5.0, 6.0, 7.0, 0.0]);
    }

    #[test]
    fn under_only_fills_what_the_top_leaves() {
        // A half covered red pixel over a fully covered glow of white.
        let mut rgba = vec![0.5, 0.0, 0.0, 0.5];
        under(&mut rgba, &[0.5], [1.0; 4], 2.0);
        assert_eq!(rgba, vec![1.0, 0.5, 0.5, 1.0]);
        let mut clear = vec![0.0; 4];
        under(&mut clear, &[0.5], [0.0, 0.0, 1.0, 0.5], 1.0);
        assert_eq!(clear, vec![0.0, 0.0, 0.25, 0.25]);
    }

    #[test]
    fn room_covers_offset_and_blur() {
        let mut s = TextStyle::new("x");
        assert_eq!(Fx::new(&s, 1.0).room(), 0.0);
        s.shadow = Some(fw_core::TextShadow {
            x: -30.0,
            y: 10.0,
            blur: 12.0,
            ..Default::default()
        });
        // Blur 12 is three box passes of radius 6: 18 pixels.
        assert_eq!(Fx::new(&s, 1.0).room(), 18.0 + 30.0 + 1.0);
        assert_eq!(Fx::new(&s, 2.0).room(), 36.0 + 60.0 + 1.0);
        s.glow = Some(fw_core::TextGlow {
            radius: 1e9,
            ..Default::default()
        });
        assert_eq!(Fx::new(&s, 1.0).room(), 301.0, "capped");
        s.glow.as_mut().unwrap().color = "teal".into();
        assert_eq!(Fx::new(&s, 1.0).room(), 49.0, "a bad colour draws no glow");
    }
}
