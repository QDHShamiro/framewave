//! Text to a premultiplied RGBA image: wrapping, alignment, outline and a
//! rounded background box. Bundled OFL fonts plus any .ttf/.otf file.

use std::collections::HashMap;
use std::path::Path;
use std::sync::Arc;

use fw_core::{Align, TextStyle, parse_color};

const BUNDLED: &[(&str, &[u8])] = &[
    (
        "anton",
        include_bytes!("../../../assets/fonts/Anton-Regular.ttf"),
    ),
    (
        "archivoblack",
        include_bytes!("../../../assets/fonts/ArchivoBlack-Regular.ttf"),
    ),
    (
        "bebasneue",
        include_bytes!("../../../assets/fonts/BebasNeue-Regular.ttf"),
    ),
    (
        "poppins",
        include_bytes!("../../../assets/fonts/Poppins-Bold.ttf"),
    ),
    (
        "poppinsbold",
        include_bytes!("../../../assets/fonts/Poppins-Bold.ttf"),
    ),
    (
        "poppinsregular",
        include_bytes!("../../../assets/fonts/Poppins-Regular.ttf"),
    ),
];

pub fn bundled_fonts() -> Vec<&'static str> {
    BUNDLED.iter().map(|(n, _)| *n).collect()
}

#[derive(Default)]
pub struct Fonts {
    cache: HashMap<String, Arc<fontdue::Font>>,
}

fn key(name: &str) -> String {
    name.chars()
        .filter(|c| c.is_alphanumeric())
        .collect::<String>()
        .to_lowercase()
}

impl Fonts {
    /// Bundled name ("Anton", "Poppins Bold"), a font file path (relative to
    /// the project), or a system font file name. Falls back to Anton.
    pub fn get(&mut self, name: &str, base: &Path) -> (Arc<fontdue::Font>, bool) {
        if let Some(f) = self.cache.get(name) {
            return (f.clone(), true);
        }
        let k = key(name);
        let bytes: Option<Vec<u8>> = BUNDLED
            .iter()
            .find(|(n, _)| *n == k)
            .map(|(_, b)| b.to_vec())
            .or_else(|| {
                let p = Path::new(name);
                let mut tries = vec![if p.is_absolute() {
                    p.to_path_buf()
                } else {
                    base.join(p)
                }];
                for dir in system_font_dirs() {
                    for ext in ["", ".ttf", ".otf", ".TTF"] {
                        tries.push(dir.join(format!("{name}{ext}")));
                    }
                }
                tries
                    .iter()
                    .filter(|t| t.is_file())
                    .find_map(|t| std::fs::read(t).ok())
            });
        let found = bytes.is_some();
        let font = bytes
            .and_then(|b| fontdue::Font::from_bytes(b, fontdue::FontSettings::default()).ok())
            .unwrap_or_else(|| {
                fontdue::Font::from_bytes(BUNDLED[0].1, fontdue::FontSettings::default())
                    .unwrap_or_else(|e| panic!("bundled font broken: {e}"))
            });
        let font = Arc::new(font);
        self.cache.insert(name.to_string(), font.clone());
        (font, found)
    }
}

fn system_font_dirs() -> Vec<std::path::PathBuf> {
    let mut v = Vec::new();
    if let Some(w) = std::env::var_os("WINDIR") {
        v.push(Path::new(&w).join("Fonts"));
    }
    if let Some(l) = std::env::var_os("LOCALAPPDATA") {
        v.push(Path::new(&l).join("Microsoft/Windows/Fonts"));
    }
    v.push("/usr/share/fonts/truetype".into());
    v.push("/Library/Fonts".into());
    v
}

pub struct TextImage {
    pub width: u32,
    pub height: u32,
    /// Premultiplied RGBA.
    pub rgba: Vec<u8>,
}

fn measure(font: &fontdue::Font, s: &str, px: f32) -> f32 {
    let mut w = 0.0;
    let mut prev = None;
    for c in s.chars() {
        if let Some(p) = prev {
            w += font.horizontal_kern(p, c, px).unwrap_or(0.0);
        }
        w += font.metrics(c, px).advance_width;
        prev = Some(c);
    }
    w
}

fn wrap(font: &fontdue::Font, text: &str, px: f32, max_w: f32) -> Vec<String> {
    let mut lines = Vec::new();
    for para in text.split('\n') {
        let mut line = String::new();
        for word in para.split_whitespace() {
            let candidate = if line.is_empty() {
                word.to_string()
            } else {
                format!("{line} {word}")
            };
            if !line.is_empty() && measure(font, &candidate, px) > max_w {
                lines.push(std::mem::take(&mut line));
                line = word.to_string();
            } else {
                line = candidate;
            }
        }
        lines.push(line);
    }
    lines
}

/// Exact squared Euclidean distance transform (Felzenszwalb) of a grid
/// holding 0 inside the shape and a big value outside.
fn edt(grid: &mut [f64], w: usize, h: usize) {
    fn pass(f: &[f64], d: &mut [f64], v: &mut [usize], z: &mut [f64]) {
        let n = f.len();
        let mut k = 0usize;
        v[0] = 0;
        z[0] = f64::NEG_INFINITY;
        z[1] = f64::INFINITY;
        for q in 1..n {
            let mut s;
            loop {
                let p = v[k];
                s = ((f[q] + (q * q) as f64) - (f[p] + (p * p) as f64))
                    / (2.0 * (q as f64 - p as f64));
                if s <= z[k] {
                    k -= 1;
                } else {
                    break;
                }
            }
            k += 1;
            v[k] = q;
            z[k] = s;
            z[k + 1] = f64::INFINITY;
        }
        k = 0;
        for (q, out) in d.iter_mut().enumerate().take(n) {
            while z[k + 1] < q as f64 {
                k += 1;
            }
            let p = v[k];
            *out = (q as f64 - p as f64).powi(2) + f[p];
        }
    }
    let n = w.max(h);
    let (mut f, mut d, mut v, mut z) = (
        vec![0f64; n],
        vec![0f64; n],
        vec![0usize; n],
        vec![0f64; n + 1],
    );
    for x in 0..w {
        for y in 0..h {
            f[y] = grid[y * w + x];
        }
        pass(&f[..h], &mut d[..h], &mut v, &mut z);
        for y in 0..h {
            grid[y * w + x] = d[y];
        }
    }
    for y in 0..h {
        f[..w].copy_from_slice(&grid[y * w..y * w + w]);
        pass(&f[..w], &mut d[..w], &mut v, &mut z);
        grid[y * w..y * w + w].copy_from_slice(&d[..w]);
    }
}

/// Renders `style` at `scale` (canvas pixels per style pixel). `max_w` is
/// the wrap width in output pixels. `extra_pad` leaves room for effects.
pub fn rasterize(
    style: &TextStyle,
    font: &fontdue::Font,
    scale: f32,
    max_w: f32,
    extra_pad: f32,
) -> TextImage {
    let px = (style.size as f32 * scale).max(1.0);
    let content = if style.uppercase {
        style.content.to_uppercase()
    } else {
        style.content.clone()
    };
    let lines = wrap(font, &content, px, max_w.max(px));
    let lm = font.horizontal_line_metrics(px);
    let (ascent, line_h) = lm
        .map(|m| (m.ascent, m.new_line_size))
        .unwrap_or((px * 0.8, px * 1.2));
    let line_h = line_h.max(px * 0.9);
    let outline = if style.outline.is_some() {
        (style.outline_width as f32 * scale).max(0.0)
    } else {
        0.0
    };
    let bg_pad = if style.background.is_some() {
        px * 0.28
    } else {
        0.0
    };
    let pad = (outline + bg_pad + extra_pad + 2.0).ceil();
    let widths: Vec<f32> = lines.iter().map(|l| measure(font, l, px)).collect();
    let text_w = widths.iter().cloned().fold(0.0, f32::max).ceil();
    let text_h = (line_h * lines.len() as f32).ceil();
    let w = (text_w + pad * 2.0) as usize;
    let h = (text_h + pad * 2.0) as usize;
    let w = w.max(2);
    let h = h.max(2);

    let mut mask = vec![0f32; w * h];
    for (li, line) in lines.iter().enumerate() {
        let shift = match style.align {
            Align::Left => 0.0,
            Align::Center => (text_w - widths[li]) / 2.0,
            Align::Right => text_w - widths[li],
        };
        let mut pen = pad + shift;
        let baseline = pad + ascent + li as f32 * line_h;
        let mut prev = None;
        for c in line.chars() {
            if let Some(p) = prev {
                pen += font.horizontal_kern(p, c, px).unwrap_or(0.0);
            }
            let (m, bmp) = font.rasterize(c, px);
            let gx = (pen + m.xmin as f32).round() as i64;
            let gy = (baseline - m.height as f32 - m.ymin as f32).round() as i64;
            for yy in 0..m.height {
                for xx in 0..m.width {
                    let (x, y) = (gx + xx as i64, gy + yy as i64);
                    if x >= 0 && y >= 0 && (x as usize) < w && (y as usize) < h {
                        let a = bmp[yy * m.width + xx] as f32 / 255.0;
                        let i = y as usize * w + x as usize;
                        mask[i] = mask[i].max(a);
                    }
                }
            }
            pen += m.advance_width;
            prev = Some(c);
        }
    }

    let fill = parse_color(&style.color).unwrap_or([1.0; 4]);
    let mut rgba = vec![0f32; w * h * 4];
    if let (Some(oc), true) = (
        style.outline.as_deref().and_then(parse_color),
        outline > 0.0,
    ) {
        let mut dist: Vec<f64> = mask
            .iter()
            .map(|&a| if a >= 0.5 { 0.0 } else { 1e10 })
            .collect();
        edt(&mut dist, w, h);
        for i in 0..w * h {
            let d = dist[i].sqrt() as f32;
            let oa = (outline + 0.5 - d).clamp(0.0, 1.0).max(mask[i]) * oc[3];
            for k in 0..3 {
                rgba[i * 4 + k] = oc[k] * oa;
            }
            rgba[i * 4 + 3] = oa;
        }
    }
    for i in 0..w * h {
        let a = mask[i] * fill[3];
        for k in 0..3 {
            rgba[i * 4 + k] = fill[k] * a + rgba[i * 4 + k] * (1.0 - a);
        }
        rgba[i * 4 + 3] = a + rgba[i * 4 + 3] * (1.0 - a);
    }
    if let Some(bg) = style.background.as_deref().and_then(parse_color) {
        let r = px * 0.22;
        let (x0, y0) = (pad - bg_pad, pad - bg_pad);
        let (x1, y1) = (pad + text_w + bg_pad, pad + text_h + bg_pad);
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
    TextImage {
        width: w as u32,
        height: h as u32,
        rgba: rgba
            .iter()
            .map(|v| (v.clamp(0.0, 1.0) * 255.0 + 0.5) as u8)
            .collect(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn outline_grows_text() {
        let mut fonts = Fonts::default();
        let (font, found) = fonts.get("Anton", Path::new("."));
        assert!(found);
        let mut s = TextStyle::new("Hello world");
        let plain = rasterize(&s, &font, 1.0, 1000.0, 0.0);
        s.outline = Some("#000000".into());
        s.outline_width = 8.0;
        let out = rasterize(&s, &font, 1.0, 1000.0, 0.0);
        assert!(out.width >= plain.width + 16);
        let opaque = |img: &TextImage| img.rgba.chunks(4).filter(|p| p[3] > 128).count();
        assert!(opaque(&out) > opaque(&plain));
    }

    #[test]
    fn wraps_long_text() {
        let mut fonts = Fonts::default();
        let (font, _) = fonts.get("Poppins", Path::new("."));
        let s = TextStyle {
            size: 60.0,
            ..TextStyle::new("one two three four five six seven")
        };
        let img = rasterize(&s, &font, 1.0, 300.0, 0.0);
        assert!(img.width <= 300 + 10);
        assert!(img.height > 60 * 2);
    }
}
