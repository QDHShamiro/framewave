//! Letter colours: outline, flat or gradient fill and highlight, and the
//! letters drawn on their own because they are blurred or split.

use fw_core::{Paint, TextStyle, parse_color};

use super::{Glyph, Glyphs, Layout};
use crate::blur::{blur, box_radius};
use crate::edt::edt;

/// Letter colours as straight RGBA: the fill, flat or a gradient across
/// the text box, and the highlight of lit letters.
struct Ink {
    flat: [f32; 4],
    paint: Option<Paint>,
    hi: Option<[f32; 4]>,
    /// Text box left, top, width and height in pixels.
    area: [f32; 4],
}

impl Ink {
    fn new(style: &TextStyle, l: &Layout) -> Ink {
        let color = parse_color(&style.color).unwrap_or([1.0; 4]);
        // `fill` wins over `color`; `none` or a bad paint keeps `color`.
        let (flat, paint) = match style.fill.as_deref().and_then(Paint::parse) {
            Some(Paint::Solid(c)) => (c, None),
            Some(p) => (color, Some(p)),
            None => (color, None),
        };
        let hi = style
            .anim
            .as_ref()
            .and_then(|a| a.highlight.as_deref())
            .and_then(parse_color);
        Ink {
            flat,
            paint,
            hi,
            area: [l.pad, l.pad, l.text_w.max(1.0), l.text_h.max(1.0)],
        }
    }

    /// Colour at pixel (x, y) when `on` (0..1) of it is lit.
    fn at(&self, x: f32, y: f32, on: f32) -> [f32; 4] {
        let fill = match &self.paint {
            Some(p) => {
                let [left, top, w, h] = self.area;
                let [r, g, b, a] = p.at((x + 0.5 - left) / w, (y + 0.5 - top) / h);
                if a > 0.0 {
                    [r / a, g / a, b / a, a]
                } else {
                    [0.0; 4]
                }
            }
            None => self.flat,
        };
        match self.hi {
            Some(hi) => [0, 1, 2, 3].map(|k| fill[k] + (hi[k] - fill[k]) * on),
            None => fill,
        }
    }
}

/// Outline colour (straight RGBA) and width in pixels.
type Edge = ([f32; 4], f32);

/// Outline and fill of every letter, premultiplied, faded where animated.
/// Blurred and split letters are drawn on their own: their outlines go
/// under the sharp letters and their fills on top, so no outline ever
/// covers a fill. `tmp` is blur scratch.
pub(super) fn letters(
    style: &TextStyle,
    l: &Layout,
    g: &Glyphs,
    px: f32,
    tmp: &mut Vec<f32>,
) -> Vec<f32> {
    let (w, h) = l.size;
    let ink = Ink::new(style, l);
    let edge = style
        .outline
        .as_deref()
        .and_then(parse_color)
        .filter(|_| l.outline > 0.0)
        .map(|oc| (oc, l.outline));
    let mut rgba = vec![0f32; w * h * 4];
    if let Some((oc, width)) = edge {
        for (p, c) in rgba.chunks_mut(4).zip(outline(&g.mask, (w, h), width)) {
            let oa = c * oc[3];
            p.copy_from_slice(&[oc[0] * oa, oc[1] * oa, oc[2] * oa, oa]);
        }
    }
    let on = |i: usize| {
        if g.mask[i] > 0.0 {
            g.lit[i] / g.mask[i]
        } else {
            0.0
        }
    };
    fill(&mut rgba, &g.mask, on, w, (0, 0), &ink);
    if let Some(fade) = &g.fade {
        for (px4, f) in rgba.chunks_mut(4).zip(fade) {
            px4.iter_mut().for_each(|v| *v *= f);
        }
    }
    if !g.loose.is_empty() {
        add_loose(&mut rgba, (w, h), &g.loose, &ink, edge, px, tmp);
    }
    rgba
}

/// How much of each pixel the outline covers: all within `width` pixels
/// of the letters in `mask` (`w`×`h`), the letters included.
fn outline(mask: &[f32], (w, h): (usize, usize), width: f32) -> Vec<f32> {
    let mut dist: Vec<f64> = mask
        .iter()
        .map(|&a| if a >= 0.5 { 0.0 } else { 1e10 })
        .collect();
    edt(&mut dist, w, h);
    dist.iter()
        .zip(mask)
        .map(|(&d, &m)| (width + 0.5 - d.sqrt() as f32).clamp(0.0, 1.0).max(m))
        .collect()
}

/// Lays the fill of the letters in `mask` (`w` wide) over `rgba`, whose
/// top left pixel sits at `at` in the text image. `on(i)` is how lit
/// pixel `i` is.
fn fill(
    rgba: &mut [f32],
    mask: &[f32],
    on: impl Fn(usize) -> f32,
    w: usize,
    at: (i64, i64),
    ink: &Ink,
) {
    for (i, &m) in mask.iter().enumerate() {
        if m == 0.0 {
            continue;
        }
        let (x, y) = ((i % w) as i64 + at.0, (i / w) as i64 + at.1);
        let col = ink.at(x as f32, y as f32, on(i));
        let a = m * col[3];
        for k in 0..3 {
            rgba[i * 4 + k] = col[k] * a + rgba[i * 4 + k] * (1.0 - a);
        }
        rgba[i * 4 + 3] = a + rgba[i * 4 + 3] * (1.0 - a);
    }
}

/// Adds the blurred and split letters to the sharp ones in `rgba`
/// (`w`×`h`): their outlines below, their fills above.
fn add_loose(
    rgba: &mut [f32],
    (w, h): (usize, usize),
    loose: &[Glyph],
    ink: &Ink,
    edge: Option<Edge>,
    px: f32,
    tmp: &mut Vec<f32>,
) {
    let mut over = vec![0f32; w * h * 4];
    let mut under = edge.map(|e| (vec![0f32; w * h * 4], e));
    for g in loose {
        let outlines = under.as_mut().map(|(u, e)| (u.as_mut_slice(), *e));
        draw_loose(&mut over, outlines, w, g, ink, px, tmp);
    }
    if let Some((under, _)) = &under {
        for (p, u) in rgba.chunks_mut(4).zip(under.chunks(4)) {
            let k = 1.0 - p[3];
            p.iter_mut().zip(u).for_each(|(v, u)| *v += u * k);
        }
    }
    for (p, o) in rgba.chunks_mut(4).zip(over.chunks(4)) {
        lay(p, [o[0], o[1], o[2], o[3]], 1.0);
    }
}

/// Draws a blurred or RGB-split letter on its own and lays its fill over
/// `over` (`w` wide) and, given an outline, the outline over its own
/// plane. `tmp` is scratch space for the blur.
fn draw_loose(
    over: &mut [f32],
    outlines: Option<(&mut [f32], Edge)>,
    w: usize,
    g: &Glyph,
    ink: &Ink,
    px: f32,
    tmp: &mut Vec<f32>,
) {
    let r = box_radius(g.look.blur * px);
    let s = (g.look.split * px).round() as i64;
    let width = outlines.as_ref().map_or(0.0, |(_, (_, width))| *width);
    let m = width.ceil() as usize + 3 * r + s.unsigned_abs() as usize + 2;
    let (sw, sh) = (g.w + 2 * m, g.h + 2 * m);
    let (ox, oy) = (g.x - m as i64, g.y - m as i64);
    let mut mask = vec![0f32; sw * sh];
    for (yy, row) in g.cov.chunks(g.w.max(1)).enumerate() {
        for (xx, &a) in row.iter().enumerate() {
            mask[(yy + m) * sw + xx + m] = a as f32 / 255.0;
        }
    }
    let mut img = vec![0f32; sw * sh * 4];
    let on = if g.look.lit { 1.0 } else { 0.0 };
    fill(&mut img, &mask, |_| on, sw, (ox, oy), ink);
    blur(&mut img, tmp, (sw, sh), 4, r);
    let mut outlines = outlines.map(|(under, (oc, width))| {
        let mut cov = outline(&mask, (sw, sh), width);
        blur(&mut cov, tmp, (sw, sh), 1, r);
        let col = [oc[0] * oc[3], oc[1] * oc[3], oc[2] * oc[3], oc[3]];
        (under, col, cov)
    });
    let (top, bottom) = g.rows;
    for y in 0..sh {
        let ty = oy + y as i64;
        if ty < top as i64 || ty >= bottom as i64 {
            continue;
        }
        for x in 0..sw as i64 {
            let tx = ox + x;
            if tx < 0 || tx >= w as i64 {
                continue;
            }
            let i = (ty as usize * w + tx as usize) * 4;
            lay(
                &mut over[i..i + 4],
                split(&img, (sw, 4), x, y, s),
                g.look.alpha,
            );
            if let Some((under, col, cov)) = outlines.as_mut() {
                let c = split(cov, (sw, 1), x, y, s);
                let src = [0, 1, 2, 3].map(|k| col[k] * c[k]);
                lay(&mut under[i..i + 4], src, g.look.alpha);
            }
        }
    }
}

/// Pixel (x, y) of a premultiplied plane of `ch` channels (colour, then
/// alpha; one channel is coverage alone), `sw` wide, with the colours
/// split `s` pixels apart: red from the right, blue from the left, so they
/// part at the letter's edges.
fn split(plane: &[f32], (sw, ch): (usize, usize), x: i64, y: usize, s: i64) -> [f32; 4] {
    let at = |x: i64, k: usize| {
        if x >= 0 && (x as usize) < sw {
            plane[(y * sw + x as usize) * ch + k.min(ch - 1)]
        } else {
            0.0
        }
    };
    let (r, g, b) = (x + s, x, x - s);
    let a = at(r, ch - 1).max(at(g, ch - 1)).max(at(b, ch - 1));
    [at(r, 0), at(g, 1), at(b, 2), a]
}

/// Lays premultiplied `src` at `alpha` over `dst`.
fn lay(dst: &mut [f32], src: [f32; 4], alpha: f32) {
    let k = 1.0 - src[3] * alpha;
    for (d, s) in dst.iter_mut().zip(src) {
        *d = s * alpha + *d * k;
    }
}
