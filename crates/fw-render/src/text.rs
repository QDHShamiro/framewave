//! Text to a premultiplied RGBA image: wrapping, alignment, gradient fill,
//! outline, drop shadow, glow, a rounded background box and letters that
//! move one by one. Bundled OFL fonts plus any .ttf/.otf file.

mod fx;
mod paint;

use std::collections::HashMap;
use std::hash::{Hash, Hasher};
use std::path::Path;
use std::sync::Arc;

use fw_core::{Align, GlyphLook, TextStyle, parse_color};

use crate::blur::box_radius;
use fx::{Fx, draw_box};
use paint::letters;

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

/// Hashes letter looks as precisely as they show in letters `px` image
/// pixels high: alpha in 1/255 steps, size and rise to a quarter pixel,
/// and the sideways move, colour split and blur radius exactly as the
/// rasteriser rounds them. Looks that hash the same draw the same blur and
/// split, at most a pixel apart.
pub fn hash_looks(looks: &[GlyphLook], px: f32, state: &mut impl Hasher) {
    let q = |v: f32, steps: f32| (v * steps).round() as i32;
    for g in looks {
        (
            q(g.alpha, 255.0),
            q(g.scale, px * 4.0),
            q(g.dx, px),
            q(g.dy, px * 4.0),
            box_radius(g.blur * px),
            q(g.split, px),
            g.mask,
            g.lit,
        )
            .hash(state);
    }
}

/// Where the glyphs went: the shape mask, the part drawn lit, for animated
/// text how visible each pixel is, and the letters drawn on their own
/// because they are blurred or split.
struct Glyphs {
    mask: Vec<f32>,
    lit: Vec<f32>,
    fade: Option<Vec<f32>>,
    loose: Vec<Glyph>,
}

/// One letter's coverage, placed at pixel (x, y), with its look and the
/// rows it may use.
struct Glyph {
    x: i64,
    y: i64,
    w: usize,
    h: usize,
    cov: Vec<u8>,
    look: GlyphLook,
    rows: (usize, usize),
}

/// The wrapped lines and where they go in an image of `size` pixels.
struct Layout {
    lines: Vec<String>,
    widths: Vec<f32>,
    text_w: f32,
    text_h: f32,
    pad: f32,
    ascent: f32,
    line_h: f32,
    outline: f32,
    bg_pad: f32,
    size: (usize, usize),
}

impl Layout {
    /// Wraps `style` at `px` pixels (`scale` canvas pixels per style pixel)
    /// and leaves `room` more pixels on every side.
    fn new(
        style: &TextStyle,
        font: &fontdue::Font,
        (px, scale): (f32, f32),
        max_w: f32,
        room: f32,
    ) -> Layout {
        let lines = wrap(font, &shown(style), px, max_w.max(px));
        let (ascent, line_h) = font
            .horizontal_line_metrics(px)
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
        // Moving letters need room too, the same all clip long so the
        // layer keeps its size and place.
        let grow_room = style.anim.as_ref().map_or(0.0, |a| px * a.style.reach());
        let pad = (outline + bg_pad + room + grow_room + 2.0).ceil();
        let widths: Vec<f32> = lines.iter().map(|l| measure(font, l, px)).collect();
        let text_w = widths.iter().cloned().fold(0.0, f32::max).ceil();
        let text_h = (line_h * lines.len() as f32).ceil();
        let w = ((text_w + pad * 2.0) as usize).max(2);
        let h = ((text_h + pad * 2.0) as usize).max(2);
        Layout {
            lines,
            widths,
            text_w,
            text_h,
            pad,
            ascent,
            line_h,
            outline,
            bg_pad,
            size: (w, h),
        }
    }

    /// Where line `li` starts inside the text box.
    fn shift(&self, align: Align, li: usize) -> f32 {
        match align {
            Align::Left => 0.0,
            Align::Center => (self.text_w - self.widths[li]) / 2.0,
            Align::Right => self.text_w - self.widths[li],
        }
    }

    /// Rows of the box of line `li`, which masked letters do not leave.
    fn band(&self, li: usize) -> (usize, usize) {
        let top = self.pad + li as f32 * self.line_h;
        let row = |y: f32| (y.round().max(0.0) as usize).min(self.size.1);
        (row(top), row(top + self.line_h))
    }
}

fn draw_glyphs(
    style: &TextStyle,
    font: &fontdue::Font,
    px: f32,
    l: &Layout,
    looks: &[GlyphLook],
) -> Glyphs {
    let (w, h) = l.size;
    let mut g = Glyphs {
        mask: vec![0f32; w * h],
        lit: vec![0f32; w * h],
        fade: (!looks.is_empty()).then(|| vec![0f32; w * h]),
        loose: Vec::new(),
    };
    let mut looks = looks.iter().copied();
    for (li, line) in l.lines.iter().enumerate() {
        let mut pen = l.pad + l.shift(style.align, li);
        let baseline = l.pad + l.ascent + li as f32 * l.line_h;
        let mut prev = None;
        for c in line.chars() {
            if let Some(p) = prev {
                pen += font.horizontal_kern(p, c, px).unwrap_or(0.0);
            }
            let m = font.metrics(c, px);
            let look = if c.is_whitespace() {
                GlyphLook {
                    alpha: 0.0,
                    ..GlyphLook::PLAIN
                }
            } else {
                looks.next().unwrap_or(GlyphLook::PLAIN)
            };
            if look.alpha > 0.0 {
                let rows = if look.mask { l.band(li) } else { (0, h) };
                let glyph = place(font, c, &m, (pen, baseline, px), look, rows);
                if box_radius(look.blur * px) > 0 || (look.split * px).round() != 0.0 {
                    g.loose.push(glyph);
                } else {
                    stamp(&mut g, &glyph, w, l.outline + 2.0);
                }
            }
            pen += m.advance_width;
            prev = Some(c);
        }
    }
    g
}

/// Rasterises letter `c` (plain metrics `m`) with its look, from the pen
/// position and baseline at `px` pixels.
fn place(
    font: &fontdue::Font,
    c: char,
    m: &fontdue::Metrics,
    (pen, baseline, px): (f32, f32, f32),
    look: GlyphLook,
    rows: (usize, usize),
) -> Glyph {
    // Scale around the glyph's centre, move by `dx`, `dy` em; sideways in
    // whole pixels, the steps `hash_looks` keys.
    let cx = pen + m.xmin as f32 + m.width as f32 / 2.0;
    let cy = baseline - m.ymin as f32 - m.height as f32 / 2.0 + look.dy * px;
    let (sm, cov) = font.rasterize(c, px * look.scale.max(0.01));
    Glyph {
        x: (cx - sm.width as f32 / 2.0).round() as i64 + (look.dx * px).round() as i64,
        y: (cy - sm.height as f32 / 2.0).round() as i64,
        w: sm.width,
        h: sm.height,
        cov,
        look,
        rows,
    }
}

/// Adds a sharp letter to the shared planes (`w` wide), within its rows.
/// `reach` grows its fade box so the outline fades with it.
fn stamp(g: &mut Glyphs, gl: &Glyph, w: usize, reach: f32) {
    let (top, bottom) = gl.rows;
    for yy in 0..gl.h {
        for xx in 0..gl.w {
            let (x, y) = (gl.x + xx as i64, gl.y + yy as i64);
            if x >= 0 && y >= top as i64 && (x as usize) < w && (y as usize) < bottom {
                let a = gl.cov[yy * gl.w + xx] as f32 / 255.0;
                let i = y as usize * w + x as usize;
                g.mask[i] = g.mask[i].max(a);
                if gl.look.lit {
                    g.lit[i] = g.lit[i].max(a);
                }
            }
        }
    }
    if let Some(fade) = g.fade.as_mut() {
        let x0 = (gl.x as f32 - reach).max(0.0) as usize;
        let y0 = (gl.y as f32 - reach).max(top as f32) as usize;
        let x1 = ((gl.x + gl.w as i64) as f32 + reach).clamp(0.0, w as f32) as usize;
        let y1 = ((gl.y + gl.h as i64) as f32 + reach).clamp(0.0, bottom as f32) as usize;
        for y in y0..y1 {
            for x in x0..x1 {
                let i = y * w + x;
                fade[i] = fade[i].max(gl.look.alpha);
            }
        }
    }
}

/// Renders `style` at `scale` (canvas pixels per style pixel). `max_w` is
/// the wrap width in output pixels. `extra_pad` leaves room for effects.
/// `looks` (from [`glyph_looks`]) animates single letters; empty = still.
/// Layers from the bottom: background box, shadow, glow, outline, fill.
pub fn rasterize(
    style: &TextStyle,
    font: &fontdue::Font,
    scale: f32,
    max_w: f32,
    extra_pad: f32,
    looks: &[GlyphLook],
) -> TextImage {
    let px = (style.size as f32 * scale).max(1.0);
    let fx = Fx::new(style, scale);
    let l = Layout::new(style, font, (px, scale), max_w, extra_pad + fx.room());
    let (w, h) = l.size;
    let glyphs = draw_glyphs(style, font, px, &l, looks);
    let mut tmp = Vec::new();
    let mut rgba = letters(style, &l, &glyphs, px, &mut tmp);
    fx.draw(&mut rgba, (w, h), &mut tmp);
    if let Some(bg) = style.background.as_deref().and_then(parse_color) {
        let (pad, grow) = (l.pad, l.bg_pad);
        let rect = [
            pad - grow,
            pad - grow,
            pad + l.text_w + grow,
            pad + l.text_h + grow,
        ];
        draw_box(&mut rgba, (w, h), bg, rect, px * 0.22);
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
mod tests;
