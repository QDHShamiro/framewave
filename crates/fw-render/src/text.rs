//! Text to a premultiplied RGBA image: wrapping, alignment, outline and a
//! rounded background box. Bundled OFL fonts plus any .ttf/.otf file.

use std::collections::HashMap;
use std::path::Path;
use std::sync::Arc;

use fw_core::{Align, GlyphLook, TextStyle, parse_color};

use crate::edt::edt;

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

fn shown(style: &TextStyle) -> String {
    if style.uppercase {
        style.content.to_uppercase()
    } else {
        style.content.clone()
    }
}

/// Look of every non-space letter of `style` at `t` seconds into a clip of
/// length `len`. Empty when the text has no animation.
pub fn glyph_looks(style: &TextStyle, t: f64, len: f64) -> Vec<GlyphLook> {
    let Some(anim) = &style.anim else {
        return Vec::new();
    };
    let content = shown(style);
    let words: Vec<&str> = content.split_whitespace().collect();
    let chars: usize = words.iter().map(|w| w.chars().count()).sum();
    let mut out = Vec::with_capacity(chars);
    for (wi, w) in words.iter().enumerate() {
        for _ in w.chars() {
            out.push(anim.look(t, len, (out.len(), chars), (wi, words.len())));
        }
    }
    out
}

/// Where the glyphs went: the shape mask, the part drawn lit and, for
/// animated text, how visible each pixel is.
struct Glyphs {
    mask: Vec<f32>,
    lit: Vec<f32>,
    fade: Option<Vec<f32>>,
}

struct Layout<'a> {
    lines: &'a [String],
    widths: &'a [f32],
    text_w: f32,
    pad: f32,
    ascent: f32,
    line_h: f32,
    reach: f32,
}

fn draw_glyphs(
    style: &TextStyle,
    font: &fontdue::Font,
    px: f32,
    (w, h): (usize, usize),
    l: &Layout,
    looks: &[GlyphLook],
) -> Glyphs {
    let mut g = Glyphs {
        mask: vec![0f32; w * h],
        lit: vec![0f32; w * h],
        fade: (!looks.is_empty()).then(|| vec![0f32; w * h]),
    };
    let mut ci = 0usize;
    for (li, line) in l.lines.iter().enumerate() {
        let shift = match style.align {
            Align::Left => 0.0,
            Align::Center => (l.text_w - l.widths[li]) / 2.0,
            Align::Right => l.text_w - l.widths[li],
        };
        let mut pen = l.pad + shift;
        let baseline = l.pad + l.ascent + li as f32 * l.line_h;
        let mut prev = None;
        for c in line.chars() {
            if let Some(p) = prev {
                pen += font.horizontal_kern(p, c, px).unwrap_or(0.0);
            }
            let m = font.metrics(c, px);
            let look = if c.is_whitespace() {
                GlyphLook::PLAIN
            } else {
                ci += 1;
                looks.get(ci - 1).copied().unwrap_or(GlyphLook::PLAIN)
            };
            if look.alpha > 0.0 && !c.is_whitespace() {
                // Scale around the glyph's centre, move by `dy` em.
                let cx = pen + m.xmin as f32 + m.width as f32 / 2.0;
                let cy = baseline - m.ymin as f32 - m.height as f32 / 2.0 + look.dy * px;
                let (sm, bmp) = font.rasterize(c, px * look.scale.max(0.01));
                let gx = (cx - sm.width as f32 / 2.0).round() as i64;
                let gy = (cy - sm.height as f32 / 2.0).round() as i64;
                for yy in 0..sm.height {
                    for xx in 0..sm.width {
                        let (x, y) = (gx + xx as i64, gy + yy as i64);
                        if x >= 0 && y >= 0 && (x as usize) < w && (y as usize) < h {
                            let a = bmp[yy * sm.width + xx] as f32 / 255.0;
                            let i = y as usize * w + x as usize;
                            g.mask[i] = g.mask[i].max(a);
                            if look.lit {
                                g.lit[i] = g.lit[i].max(a);
                            }
                        }
                    }
                }
                if let Some(fade) = g.fade.as_mut() {
                    let r = l.reach;
                    let x0 = (gx as f32 - r).max(0.0) as usize;
                    let y0 = (gy as f32 - r).max(0.0) as usize;
                    let x1 = ((gx + sm.width as i64) as f32 + r).clamp(0.0, w as f32) as usize;
                    let y1 = ((gy + sm.height as i64) as f32 + r).clamp(0.0, h as f32) as usize;
                    for y in y0..y1 {
                        for x in x0..x1 {
                            let i = y * w + x;
                            fade[i] = fade[i].max(look.alpha);
                        }
                    }
                }
            }
            pen += m.advance_width;
            prev = Some(c);
        }
    }
    g
}

/// Renders `style` at `scale` (canvas pixels per style pixel). `max_w` is
/// the wrap width in output pixels. `extra_pad` leaves room for effects.
/// `looks` (from [`glyph_looks`]) animates single letters; empty = still.
pub fn rasterize(
    style: &TextStyle,
    font: &fontdue::Font,
    scale: f32,
    max_w: f32,
    extra_pad: f32,
    looks: &[GlyphLook],
) -> TextImage {
    let px = (style.size as f32 * scale).max(1.0);
    let content = shown(style);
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
    let grow_room = if style.anim.is_some() { px * 0.4 } else { 0.0 };
    let pad = (outline + bg_pad + extra_pad + grow_room + 2.0).ceil();
    let widths: Vec<f32> = lines.iter().map(|l| measure(font, l, px)).collect();
    let text_w = widths.iter().cloned().fold(0.0, f32::max).ceil();
    let text_h = (line_h * lines.len() as f32).ceil();
    let w = (text_w + pad * 2.0) as usize;
    let h = (text_h + pad * 2.0) as usize;
    let w = w.max(2);
    let h = h.max(2);

    let layout = Layout {
        lines: &lines,
        widths: &widths,
        text_w,
        pad,
        ascent,
        line_h,
        reach: outline + 2.0,
    };
    let Glyphs { mask, lit, fade } = draw_glyphs(style, font, px, (w, h), &layout, looks);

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
    let hi = style
        .anim
        .as_ref()
        .and_then(|a| a.highlight.as_deref())
        .and_then(parse_color)
        .unwrap_or(fill);
    for i in 0..w * h {
        let on = if mask[i] > 0.0 { lit[i] / mask[i] } else { 0.0 };
        let col: [f32; 4] = [0, 1, 2, 3].map(|k| fill[k] + (hi[k] - fill[k]) * on);
        let a = mask[i] * col[3];
        for k in 0..3 {
            rgba[i * 4 + k] = col[k] * a + rgba[i * 4 + k] * (1.0 - a);
        }
        rgba[i * 4 + 3] = a + rgba[i * 4 + 3] * (1.0 - a);
    }
    if let Some(fade) = &fade {
        for (px4, f) in rgba.chunks_mut(4).zip(fade) {
            px4.iter_mut().for_each(|v| *v *= f);
        }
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
        let plain = rasterize(&s, &font, 1.0, 1000.0, 0.0, &[]);
        s.outline = Some("#000000".into());
        s.outline_width = 8.0;
        let out = rasterize(&s, &font, 1.0, 1000.0, 0.0, &[]);
        assert!(out.width >= plain.width + 16);
        let opaque = |img: &TextImage| img.rgba.chunks(4).filter(|p| p[3] > 128).count();
        assert!(opaque(&out) > opaque(&plain));
    }

    #[test]
    fn typewriter_and_karaoke_change_the_image() {
        use fw_core::{TextAnim, TextMotion};
        let mut fonts = Fonts::default();
        let (font, _) = fonts.get("Anton", Path::new("."));
        let mut s = TextStyle::new("ONE TWO");
        s.outline = Some("#000000".into());
        s.outline_width = 6.0;
        let opaque = |img: &TextImage| img.rgba.chunks(4).filter(|p| p[3] > 128).count();
        let yellow = |img: &TextImage| {
            img.rgba
                .chunks(4)
                .filter(|p| p[3] > 200 && p[0] > 200 && p[1] > 150 && p[2] < 80)
                .count()
        };
        let full = rasterize(&s, &font, 1.0, 1000.0, 0.0, &[]);
        s.anim = Some(TextAnim {
            style: TextMotion::Typewriter,
            per: 0.1,
            times: vec![],
            highlight: Some("#ffd400".into()),
        });
        let half = rasterize(&s, &font, 1.0, 1000.0, 0.0, &glyph_looks(&s, 0.25, 1.0));
        assert_eq!(glyph_looks(&s, 0.25, 1.0).len(), 6);
        assert!(
            opaque(&half) * 3 < opaque(&full) * 2,
            "typewriter hides letters"
        );
        assert!(opaque(&half) > 0);
        s.anim.as_mut().unwrap().style = TextMotion::Karaoke;
        let k = rasterize(&s, &font, 1.0, 1000.0, 0.0, &glyph_looks(&s, 0.1, 1.0));
        assert!(yellow(&k) > 50, "spoken word is yellow");
        assert_eq!(yellow(&full), 0);
    }

    #[test]
    fn wraps_long_text() {
        let mut fonts = Fonts::default();
        let (font, _) = fonts.get("Poppins", Path::new("."));
        let s = TextStyle {
            size: 60.0,
            ..TextStyle::new("one two three four five six seven")
        };
        let img = rasterize(&s, &font, 1.0, 300.0, 0.0, &[]);
        assert!(img.width <= 300 + 10);
        assert!(img.height > 60 * 2);
    }
}
