//! Shape layers: what a shape looks like at one moment, the texture that
//! holds it and the uniform of the SDF shader (`shaders::SHAPE`). Outline
//! lengths here match the path positions the shader measures, so trim
//! paths and dashes line up with the drawing.

use std::f64::consts::{FRAC_PI_2, PI, TAU};

use fw_core::{Anim, Paint, ShapeKind, ShapeStyle};

/// Size of the shader uniform in bytes.
pub const UNIFORM_BYTES: u64 = 208;
// The uniform must fit one arena slot.
const _: () = assert!(UNIFORM_BYTES <= crate::gpu::SLOT);

/// Room for antialiasing on every side of the texture, in texture pixels.
const EDGE: f64 = 2.0;

/// Trim windows this short show nothing.
const EPS: f64 = 1e-6;

/// A shape at one moment, in project pixels from [`Frame::at`] and in
/// texture pixels in a [`Plan`].
#[derive(Debug, Clone, PartialEq)]
pub struct Frame {
    pub kind: ShapeKind,
    /// Box width and height.
    pub size: (f64, f64),
    pub radius: f64,
    pub stroke_width: f64,
    pub feather: f64,
    pub points: u32,
    pub inner: f64,
    /// Visible part of the outline: start and length in turns.
    pub trim: (f64, f64),
    /// Dash on and off lengths.
    pub dash: Option<(f64, f64)>,
    /// Paints that show; `None` when unset or hidden.
    pub fill: Option<Paint>,
    pub stroke: Option<Paint>,
}

impl Frame {
    /// `style` at local time `t`. A line is drawn with its stroke paint (or
    /// its fill paint); an empty trim window hides the outline, and for a
    /// pie the slice too.
    pub fn at(style: &ShapeStyle, t: f64) -> Frame {
        let v = |a: &Anim| finite(a.at(t));
        let trim = trim_window(
            v(&style.trim_start),
            v(&style.trim_end),
            v(&style.trim_offset),
        );
        let stroke_width = v(&style.stroke_width).max(0.0);
        let dash = match style.dash.as_slice() {
            [on, off] if *on >= 0.0 && *off > 0.0 && (on + off).is_finite() => Some((*on, *off)),
            _ => None,
        };
        let fill = Paint::parse(&style.fill);
        let stroke = style.stroke.as_deref().and_then(Paint::parse);
        let (fill, stroke) = match style.kind {
            ShapeKind::Line => (None, stroke.or(fill)),
            _ => (fill, stroke),
        };
        let shows = trim.1 > EPS;
        let solid = dash.is_none_or(|(on, _)| on > 0.0);
        Frame {
            kind: style.kind,
            size: (v(&style.width).max(0.0), v(&style.height).max(0.0)),
            radius: v(&style.radius).max(0.0),
            stroke_width,
            feather: finite(style.feather).max(0.0),
            points: style.points.clamp(3, 64),
            inner: style.inner.clamp(0.05, 1.0),
            trim,
            dash,
            fill: fill.filter(|_| style.kind != ShapeKind::Pie || shows),
            stroke: stroke.filter(|_| stroke_width > 0.0 && shows && solid),
        }
    }

    fn scaled(self, k: f64) -> Frame {
        Frame {
            size: (self.size.0 * k, self.size.1 * k),
            radius: self.radius * k,
            stroke_width: self.stroke_width * k,
            feather: self.feather * k,
            dash: self.dash.map(|(on, off)| (on * k, off * k)),
            ..self
        }
    }
}

/// The layer texture of a shape and the shape inside it.
#[derive(Debug, Clone, PartialEq)]
pub struct Plan {
    /// Texture size, even so the shape's centre falls between pixels.
    pub tex: (u32, u32),
    /// Texture pixels per project pixel.
    pub k: f64,
    /// The shape in texture pixels, centred in the texture.
    pub frame: Frame,
}

/// Plans the layer of `style` at local time `t`, drawn at `k` texture
/// pixels per project pixel. The texture holds the box at its largest over
/// the animation plus, on every side, half the stroke, the feather, `extra`
/// project pixels for effects and 2 px for antialiasing, so its size stays
/// the same while values animate. `k` shrinks when the texture would pass
/// `max_tex`. `None` when nothing shows.
pub fn plan(style: &ShapeStyle, t: f64, k: f64, extra: f64, max_tex: u32) -> Option<Plan> {
    let frame = Frame::at(style, t);
    if frame.fill.is_none() && frame.stroke.is_none() {
        return None;
    }
    let peak = |a: &Anim| finite(a.max_value().max(a.at(t))).max(0.0);
    let margin = peak(&style.stroke_width) / 2.0 + frame.feather + extra.max(0.0);
    let (w, h) = (peak(&style.width), peak(&style.height));
    let side = |b: f64, k: f64| (b + 2.0 * margin) * k + 2.0 * EDGE;
    let cap = (max_tex & !1).max(8);
    let longest = side(w.max(h), k);
    let k = if longest > cap as f64 {
        k * (cap as f64 - 2.0 * EDGE) / (longest - 2.0 * EDGE)
    } else {
        k
    };
    let even = |v: f64| ((v.ceil() as u32).max(2).saturating_add(1) & !1).min(cap);
    Some(Plan {
        tex: (even(side(w, k)), even(side(h, k))),
        k,
        frame: frame.scaled(k),
    })
}

/// Visible part of an outline as (start, length) in turns. Start and end
/// are clamped to 0..1 and swapped when start is after end (like After
/// Effects), then `offset` turns move the window round the path.
pub fn trim_window(start: f64, end: f64, offset: f64) -> (f64, f64) {
    let (a, b) = (start.clamp(0.0, 1.0), end.clamp(0.0, 1.0));
    let (a, b) = if a > b { (b, a) } else { (a, b) };
    let len = if b - a > 1.0 - EPS { 1.0 } else { b - a };
    let start = (a + offset).rem_euclid(1.0);
    (if start < 1.0 { start } else { 0.0 }, len)
}

/// Outline length of `f`: exact for boxes, polygons, stars, lines and
/// circles, Ramanujan's length for ellipses (whose path positions go by
/// angle). A pie's outline runs out along the start edge, round the arc
/// and back in along the end edge.
pub fn perimeter(f: &Frame) -> f64 {
    let (w, h) = f.size;
    match f.kind {
        ShapeKind::Rect => {
            let r = corner(f);
            2.0 * (w + h) - 8.0 * r + TAU * r
        }
        ShapeKind::Ellipse => ellipse_perimeter(w / 2.0, h / 2.0),
        ShapeKind::Line => w,
        ShapeKind::Star | ShapeKind::Polygon => 2.0 * f.points as f64 * Star::of(f).half,
        ShapeKind::Pie => {
            let (a, b) = (w / 2.0, h / 2.0);
            let (start, len) = f.trim;
            let arc = len * ellipse_perimeter(a, b);
            if len >= 1.0 {
                arc
            } else {
                rim(a, b, start) + arc + rim(a, b, start + len)
            }
        }
    }
}

/// Ellipse outline length from its half axes (Ramanujan's second formula).
pub fn ellipse_perimeter(a: f64, b: f64) -> f64 {
    if a + b <= 0.0 {
        return 0.0;
    }
    let h = ((a - b) / (a + b)).powi(2);
    PI * (a + b) * (1.0 + 3.0 * h / (10.0 + (4.0 - 3.0 * h).sqrt()))
}

/// Distance from the centre to the ellipse rim, `turns` round from the top.
fn rim(a: f64, b: f64, turns: f64) -> f64 {
    let (s, c) = (turns * TAU).sin_cos();
    (a * s).hypot(b * c)
}

/// Corner rounding the shader draws: at most half the short side of a box,
/// at most the edge distance of a star or polygon.
fn corner(f: &Frame) -> f64 {
    match f.kind {
        ShapeKind::Rect => f.radius.min(f.size.0.min(f.size.1) / 2.0),
        ShapeKind::Star | ShapeKind::Polygon => Star::of(f).rho,
        _ => 0.0,
    }
}

/// A star or regular polygon (a star whose inner corners sit on the edge
/// midpoints), one tip up, sized to the box's short side. Round tips come
/// from a smaller star grown by `rho`, which keeps every edge in place.
#[derive(Debug, Clone, Copy, PartialEq)]
struct Star {
    /// Distance of the tips and of the inner corners from the centre.
    outer: f64,
    inner: f64,
    /// Tip rounding, at most the distance of the edges from the centre.
    rho: f64,
    /// Scale of the smaller star.
    shrink: f64,
    /// Straight length the rounding takes off an edge at its tip.
    tangent: f64,
    /// Angle of half a tip's arc.
    fillet: f64,
    /// Length of an edge from a tip to an inner corner.
    edge: f64,
    /// Outline length from a tip to the next inner corner.
    half: f64,
}

impl Star {
    fn of(f: &Frame) -> Star {
        let an = PI / f.points as f64;
        let outer = f.size.0.min(f.size.1) / 2.0;
        let ratio = match f.kind {
            ShapeKind::Polygon => an.cos(),
            _ => f.inner,
        };
        let inner = outer * ratio;
        let (ex, ey) = (inner * an.cos() - outer, inner * an.sin());
        let edge = ex.hypot(ey);
        let apothem = if edge > 0.0 { outer * ey / edge } else { 0.0 };
        let rho = f.radius.clamp(0.0, apothem);
        let half_tip = ey.atan2(-ex);
        let tangent = if rho > 0.0 { rho / half_tip.tan() } else { 0.0 };
        let fillet = FRAC_PI_2 - half_tip;
        Star {
            outer,
            inner,
            rho,
            shrink: if apothem > 0.0 {
                1.0 - rho / apothem
            } else {
                1.0
            },
            tangent,
            fillet,
            edge,
            half: rho * fillet + edge - tangent,
        }
    }
}

/// Antialiased edge width in texture pixels for a layer drawn with
/// `squeeze` texture pixels per canvas pixel: one canvas pixel, so a layer
/// shown smaller than its texture keeps smooth edges without mipmaps. At
/// least one texture pixel, at most what the [`EDGE`] room holds.
pub fn edge_width(squeeze: f64) -> f64 {
    if squeeze > 1.0 {
        squeeze.min(2.0 * EDGE)
    } else {
        1.0
    }
}

/// The shader uniform for `f` in a texture of size `tex`, with edges `aa`
/// texture pixels wide (from [`edge_width`]): seven rows of shape values,
/// then the fill and stroke paints from [`Paint::gpu`].
pub fn uniform(f: &Frame, tex: (u32, u32), aa: f64) -> [f32; 52] {
    let (w, h) = f.size;
    let (start, len) = f.trim;
    let trimmed = f.kind != ShapeKind::Pie && len < 1.0;
    let mut path = [perimeter(f), start, len, flag(trimmed)];
    let (mut k0, mut k1) = ([0.0; 4], [0.0; 4]);
    match f.kind {
        ShapeKind::Star | ShapeKind::Polygon => {
            let s = Star::of(f);
            k0 = [s.outer, s.inner, s.shrink, s.tangent];
            k1 = [s.fillet, s.edge, s.half, 0.0];
        }
        ShapeKind::Pie => {
            let (a, b) = (w / 2.0, h / 2.0);
            // Dashes start at the centre; the slice itself is the trim.
            path = [path[0], 0.0, 1.0, 0.0];
            let pe = ellipse_perimeter(a, b);
            k0 = [rim(a, b, start), rim(a, b, start + len), pe, 0.0];
            k1 = [start, len, 0.0, 0.0];
        }
        _ => {}
    }
    let (on, off) = f.dash.unwrap_or((0.0, 0.0));
    let rows = [
        [tex.0 as f64, tex.1 as f64, w / 2.0, h / 2.0],
        [kind_id(f.kind), corner(f), f.points as f64, f.feather],
        [
            f.stroke_width,
            flag(f.fill.is_some()),
            flag(f.stroke.is_some()),
            aa,
        ],
        path,
        [on, off, flag(f.dash.is_some()), 0.0],
        k0,
        k1,
    ];
    let paint = |p: Option<Paint>| p.map_or([[0.0; 4]; 3], |p| p.gpu());
    let head = rows.into_iter().flatten().map(|v| v as f32);
    let paints = [paint(f.fill), paint(f.stroke)].into_iter().flatten();
    let mut out = [0.0; 52];
    for (o, v) in out.iter_mut().zip(head.chain(paints.flatten())) {
        *o = v;
    }
    out
}

fn kind_id(k: ShapeKind) -> f64 {
    match k {
        ShapeKind::Rect => 0.0,
        ShapeKind::Ellipse => 1.0,
        ShapeKind::Line => 2.0,
        ShapeKind::Star => 3.0,
        ShapeKind::Polygon => 4.0,
        ShapeKind::Pie => 5.0,
    }
}

fn flag(on: bool) -> f64 {
    if on { 1.0 } else { 0.0 }
}

fn finite(v: f64) -> f64 {
    if v.is_finite() { v } else { 0.0 }
}

#[cfg(test)]
mod tests {
    use super::*;
    use fw_core::Key;

    fn frame(kind: ShapeKind, w: f64, h: f64) -> Frame {
        Frame {
            size: (w, h),
            ..Frame::at(&ShapeStyle::new(kind), 0.0)
        }
    }

    fn close(a: f64, b: f64) -> bool {
        (a - b).abs() < 1e-6 * b.abs().max(1.0)
    }

    #[test]
    fn box_and_line_lengths() {
        let mut f = frame(ShapeKind::Rect, 200.0, 100.0);
        assert!(close(perimeter(&f), 600.0));
        f.radius = 20.0;
        assert!(close(perimeter(&f), 600.0 - 160.0 + TAU * 20.0));
        // Rounding stops at half the short side: a stadium.
        f.radius = 500.0;
        assert!(close(perimeter(&f), 200.0 + TAU * 50.0));
        assert!(close(perimeter(&frame(ShapeKind::Line, 300.0, 8.0)), 300.0));
    }

    #[test]
    fn ellipse_lengths() {
        let circle = frame(ShapeKind::Ellipse, 100.0, 100.0);
        assert!(close(perimeter(&circle), PI * 100.0));
        // Half axes 2 and 1: 9.688448...
        assert!((ellipse_perimeter(2.0, 1.0) - 9.688448).abs() < 1e-5);
        assert_eq!(ellipse_perimeter(0.0, 0.0), 0.0);
    }

    #[test]
    fn polygon_and_star_lengths() {
        let mut f = frame(ShapeKind::Polygon, 200.0, 200.0);
        f.points = 6;
        assert!(close(perimeter(&f), 600.0), "hexagon side = radius");
        f.points = 4;
        let side = 100.0 * 2f64.sqrt();
        assert!(close(perimeter(&f), 4.0 * side));
        // Round corners keep the edges: four quarter circles replace twice
        // the radius of every side.
        f.radius = 10.0;
        assert!(close(perimeter(&f), 4.0 * (side - 20.0) + TAU * 10.0));
        let mut s = frame(ShapeKind::Star, 200.0, 300.0);
        s.inner = 0.5;
        let edge = (100f64.powi(2) + 50f64.powi(2) - 1e4 * (PI / 5.0).cos()).sqrt();
        assert!(close(perimeter(&s), 10.0 * edge));
    }

    #[test]
    fn rounding_keeps_star_edges() {
        let mut f = frame(ShapeKind::Star, 200.0, 200.0);
        f.radius = 8.0;
        let s = Star::of(&f);
        assert_eq!(s.outer, 100.0);
        assert!(close(s.inner, 45.0));
        // The round tip stays inside the sharp one.
        assert!(s.outer * s.shrink + s.rho < s.outer);
        // Too much rounding stops at the edge distance: a circle.
        f.radius = 1000.0;
        assert!(close(Star::of(&f).shrink, 0.0));
    }

    #[test]
    fn pie_lengths() {
        let mut f = frame(ShapeKind::Pie, 100.0, 100.0);
        assert!(close(perimeter(&f), PI * 100.0));
        f.trim = (0.0, 0.25);
        assert!(close(perimeter(&f), 100.0 + PI * 25.0));
    }

    #[test]
    fn trim_windows() {
        let is = |(a, l): (f64, f64), (b, m): (f64, f64)| close(a, b) && close(l, m);
        assert!(is(trim_window(0.0, 1.0, 0.0), (0.0, 1.0)));
        assert!(is(trim_window(0.8, 0.2, 0.0), (0.2, 0.6)), "swapped");
        assert!(is(trim_window(0.0, 0.5, 0.75), (0.75, 0.5)));
        assert!(is(trim_window(0.25, 0.5, -0.5), (0.75, 0.25)));
        assert!(is(trim_window(-0.5, 1.5, 2.0), (0.0, 1.0)), "clamped");
        assert!(is(trim_window(0.3, 0.3, 0.0), (0.3, 0.0)));
    }

    #[test]
    fn hidden_parts_draw_nothing() {
        let mut s = ShapeStyle::new(ShapeKind::Ellipse);
        s.fill = "none".into();
        assert!(plan(&s, 0.0, 1.0, 0.0, 8192).is_none());
        s.stroke = Some("#ffffff".into());
        assert!(plan(&s, 0.0, 1.0, 0.0, 8192).is_none(), "no stroke width");
        s.stroke_width = Anim::Const(4.0);
        assert!(plan(&s, 0.0, 1.0, 0.0, 8192).is_some());
        s.trim_end = Anim::Const(0.0);
        assert!(plan(&s, 0.0, 1.0, 0.0, 8192).is_none(), "trimmed away");
        // A line uses its fill when it has no stroke.
        let mut line = ShapeStyle::new(ShapeKind::Line);
        line.stroke_width = Anim::Const(6.0);
        let f = Frame::at(&line, 0.0);
        assert!(f.fill.is_none() && f.stroke.is_some());
    }

    #[test]
    fn texture_holds_box_stroke_and_feather() {
        let mut s = ShapeStyle::new(ShapeKind::Rect);
        s.width = Anim::Const(300.0);
        s.height = Anim::Const(101.0);
        s.stroke = Some("#000000".into());
        s.stroke_width = Anim::Const(10.0);
        s.feather = 3.0;
        let p = plan(&s, 0.0, 2.0, 0.0, 8192).unwrap();
        // (box + 2 * (5 + 3)) * 2 + 2 * 2, rounded up to even.
        assert_eq!(p.tex, (636, 238));
        assert_eq!(p.frame.size, (600.0, 202.0));
        assert_eq!(p.frame.stroke_width, 20.0);
        // A keyframed size keeps one texture size for the whole animation.
        let key = |t: f64, v: f64| Key {
            t,
            v,
            ease: Default::default(),
        };
        s.width = Anim::Keys(vec![key(0.0, 100.0), key(1.0, 300.0)]);
        let early = plan(&s, 0.0, 2.0, 0.0, 8192).unwrap();
        assert_eq!(early.tex, p.tex);
        assert_eq!(early.frame.size.0, 200.0);
        // Too big for the GPU: drawn at a lower resolution.
        let small = plan(&s, 0.0, 2.0, 0.0, 400).unwrap();
        assert_eq!(small.tex.0, 400);
        assert!(small.k < 2.0 && small.tex.1 < 238);
    }

    #[test]
    fn uniform_layout() {
        let mut s = ShapeStyle::new(ShapeKind::Rect);
        s.width = Anim::Const(200.0);
        s.height = Anim::Const(100.0);
        s.radius = Anim::Const(80.0);
        s.fill = "linear(#ff0000,#0000ff,90)".into();
        s.stroke = Some("#00ff00".into());
        s.stroke_width = Anim::Const(4.0);
        s.dash = vec![10.0, 5.0];
        s.trim_end = Anim::Const(0.5);
        let p = plan(&s, 0.0, 1.0, 0.0, 8192).unwrap();
        let u = uniform(&p.frame, p.tex, 2.5);
        assert_eq!(std::mem::size_of_val(&u) as u64, UNIFORM_BYTES);
        assert_eq!(u[..4], [p.tex.0 as f32, p.tex.1 as f32, 100.0, 50.0]);
        // kind, radius clamped to half the short side, points, feather
        assert_eq!(u[4..8], [0.0, 50.0, 5.0, 0.0]);
        // stroke width, fill and stroke flags, edge width
        assert_eq!(u[8..12], [4.0, 1.0, 1.0, 2.5]);
        let per = (200.0 + TAU * 50.0) as f32;
        assert_eq!(u[12..16], [per, 0.0, 0.5, 1.0]);
        assert_eq!(u[16..20], [10.0, 5.0, 1.0, 0.0]);
        assert_eq!(u[28..36], [1.0, 90.0, 0.0, 0.0, 1.0, 0.0, 0.0, 1.0]);
        assert_eq!(u[40..48], [0.0, 0.0, 0.0, 0.0, 0.0, 1.0, 0.0, 1.0]);
        // A full outline skips the path work in the shader.
        s.trim_end = Anim::one();
        s.dash.clear();
        let full = uniform(&plan(&s, 0.0, 1.0, 0.0, 8192).unwrap().frame, p.tex, 1.0);
        assert_eq!((full[15], full[18]), (0.0, 0.0));
        s.kind = ShapeKind::Star;
        s.trim_end = Anim::Const(0.5);
        let star = uniform(&plan(&s, 0.0, 1.0, 0.0, 8192).unwrap().frame, p.tex, 1.0);
        assert_eq!((star[4], star[15]), (3.0, 1.0));
    }

    #[test]
    fn pie_uniform_carries_the_slice() {
        let mut s = ShapeStyle::new(ShapeKind::Pie);
        s.width = Anim::Const(100.0);
        s.height = Anim::Const(100.0);
        s.trim_start = Anim::Const(0.25);
        s.trim_end = Anim::Const(0.5);
        let p = plan(&s, 0.0, 1.0, 0.0, 8192).unwrap();
        let u = uniform(&p.frame, p.tex, 1.0);
        // Never trimmed as a stroke; dashes start at the centre.
        assert_eq!(u[13..16], [0.0, 1.0, 0.0]);
        assert_eq!(u[20..23], [50.0, 50.0, (PI * 100.0) as f32]);
        assert_eq!(u[24..26], [0.25, 0.25]);
    }

    #[test]
    fn edges_stay_one_canvas_pixel_wide() {
        // Shown at texture size or larger: one texture pixel.
        assert_eq!(edge_width(1.0), 1.0);
        assert_eq!(edge_width(0.25), 1.0);
        // Shown at half size: two texture pixels make one canvas pixel.
        assert_eq!(edge_width(2.0), 2.0);
        // Never wider than the texture's room, and a layer shown at scale 0
        // (or a broken scale) still gets an edge.
        assert_eq!(edge_width(16.0), 2.0 * EDGE);
        assert_eq!(edge_width(f64::INFINITY), 2.0 * EDGE);
        assert_eq!(edge_width(f64::NAN), 1.0);
    }
}
