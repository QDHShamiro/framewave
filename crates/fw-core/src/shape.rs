//! Vector shapes (boxes, circles, lines, stars, pie slices) for motion
//! graphics. The renderer draws them on the GPU as signed distance fields,
//! so they stay sharp at any size and every value can be keyframed.

use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

use crate::anim::Anim;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum ShapeKind {
    /// Box with optional round corners (`radius`).
    #[default]
    Rect,
    /// Circle or oval filling the box.
    Ellipse,
    /// Straight line across the middle of the box, from the left edge to
    /// the right edge, `stroke_width` thick.
    Line,
    /// Star with `points` tips; `inner` = inner radius / outer radius.
    Star,
    /// Regular polygon with `points` corners.
    Polygon,
    /// Pie slice of the ellipse from `trim_start` to `trim_end`
    /// (0..1 = one turn, starting at the top, clockwise).
    Pie,
}

impl ShapeKind {
    pub const ALL: [ShapeKind; 6] = [
        ShapeKind::Rect,
        ShapeKind::Ellipse,
        ShapeKind::Line,
        ShapeKind::Star,
        ShapeKind::Polygon,
        ShapeKind::Pie,
    ];

    pub fn name(&self) -> &'static str {
        match self {
            ShapeKind::Rect => "rect",
            ShapeKind::Ellipse => "ellipse",
            ShapeKind::Line => "line",
            ShapeKind::Star => "star",
            ShapeKind::Polygon => "polygon",
            ShapeKind::Pie => "pie",
        }
    }

    pub fn parse(s: &str) -> Option<ShapeKind> {
        let s = s.trim().to_ascii_lowercase();
        let s = match s.as_str() {
            "rectangle" | "box" | "square" => "rect",
            "circle" | "oval" => "ellipse",
            "triangle" | "hexagon" => "polygon",
            other => other,
        };
        ShapeKind::ALL.into_iter().find(|k| k.name() == s)
    }
}

/// A vector shape. Sizes are canvas pixels before `transform.scale`; the
/// layer is the shape's box, so `transform` moves, scales and turns it like
/// any other layer.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct ShapeStyle {
    #[serde(default)]
    pub kind: ShapeKind,
    /// Box width in pixels.
    #[serde(default = "side")]
    pub width: Anim,
    /// Box height in pixels.
    #[serde(default = "side")]
    pub height: Anim,
    /// Corner rounding in pixels (rect, polygon, star), at most half the
    /// short side.
    #[serde(default, skip_serializing_if = "is_zero")]
    pub radius: Anim,
    /// Corners of a polygon or tips of a star, 3..=64.
    #[serde(default = "five", skip_serializing_if = "is_five")]
    pub points: u32,
    /// Star inner radius as a share of the outer radius, 0.05..=1.
    #[serde(default = "inner", skip_serializing_if = "is_inner")]
    pub inner: f64,
    /// Fill: `#rrggbbaa`, `linear(#a,#b,deg)`, `radial(#a,#b)` or `none`.
    #[serde(default = "white", skip_serializing_if = "is_white")]
    pub fill: String,
    /// Outline colour or gradient; unset = no outline.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub stroke: Option<String>,
    /// Outline thickness in pixels, centred on the edge.
    #[serde(default, skip_serializing_if = "is_zero")]
    pub stroke_width: Anim,
    /// Dashed outline: `[on, off]` lengths in pixels. Empty = solid.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub dash: Vec<f64>,
    /// Soft edge in pixels (0 = crisp but antialiased).
    #[serde(default, skip_serializing_if = "is_zero_f")]
    pub feather: f64,
    /// Start of the visible outline, 0..1 along the path (After Effects
    /// "Trim Paths"). For `pie` the start of the slice.
    #[serde(default, skip_serializing_if = "is_zero")]
    pub trim_start: Anim,
    /// End of the visible outline, 0..1 along the path. Animate 0 -> 1 to
    /// draw the outline on. For `pie` the end of the slice.
    #[serde(default = "Anim::one", skip_serializing_if = "is_one")]
    pub trim_end: Anim,
    /// Moves the trim window along the path, in turns (1 = once around).
    #[serde(default, skip_serializing_if = "is_zero")]
    pub trim_offset: Anim,
}

fn side() -> Anim {
    Anim::Const(400.0)
}
fn five() -> u32 {
    5
}
fn is_five(v: &u32) -> bool {
    *v == 5
}
fn inner() -> f64 {
    0.45
}
fn is_inner(v: &f64) -> bool {
    *v == 0.45
}
fn white() -> String {
    "#ffffff".into()
}
fn is_white(s: &String) -> bool {
    s == "#ffffff"
}
fn is_zero(a: &Anim) -> bool {
    a.is_const(0.0)
}
fn is_one(a: &Anim) -> bool {
    a.is_const(1.0)
}
fn is_zero_f(v: &f64) -> bool {
    *v == 0.0
}

impl Default for ShapeStyle {
    fn default() -> Self {
        ShapeStyle::new(ShapeKind::Rect)
    }
}

impl ShapeStyle {
    /// A white `kind` in a 400 x 400 box.
    pub fn new(kind: ShapeKind) -> Self {
        ShapeStyle {
            kind,
            width: side(),
            height: side(),
            radius: Anim::Const(0.0),
            points: five(),
            inner: inner(),
            fill: white(),
            stroke: None,
            stroke_width: Anim::Const(0.0),
            dash: Vec::new(),
            feather: 0.0,
            trim_start: Anim::Const(0.0),
            trim_end: Anim::one(),
            trim_offset: Anim::Const(0.0),
        }
    }

    /// Fields that take keyframes, as `shape.<name>` paths.
    pub const ANIMATED: [&'static str; 7] = [
        "width",
        "height",
        "radius",
        "stroke_width",
        "trim_start",
        "trim_end",
        "trim_offset",
    ];

    /// The animatable field `name` (one of [`ShapeStyle::ANIMATED`]).
    pub fn anim_mut(&mut self, name: &str) -> Option<&mut Anim> {
        Some(match name {
            "width" => &mut self.width,
            "height" => &mut self.height,
            "radius" => &mut self.radius,
            "stroke_width" => &mut self.stroke_width,
            "trim_start" => &mut self.trim_start,
            "trim_end" => &mut self.trim_end,
            "trim_offset" => &mut self.trim_offset,
            _ => return None,
        })
    }

    /// Every animatable field, for edits that move all keys at once.
    pub fn anims_mut(&mut self) -> [&mut Anim; 7] {
        [
            &mut self.width,
            &mut self.height,
            &mut self.radius,
            &mut self.stroke_width,
            &mut self.trim_start,
            &mut self.trim_end,
            &mut self.trim_offset,
        ]
    }

    /// Largest box size over the whole animation, in pixels.
    pub fn max_size(&self) -> (f64, f64) {
        (self.width.max_value(), self.height.max_value())
    }

    /// Problems an AI agent can fix from the text alone.
    pub fn problems(&self) -> Vec<String> {
        let mut out = self.paint_problems();
        out.extend(self.geometry_problems());
        out
    }

    /// Why the outline never draws, if it does not. A line is all outline,
    /// drawn with its stroke paint or else its fill.
    pub fn outline_hidden(&self) -> Option<&'static str> {
        let paint = |s: &str| !crate::paint::is_none(s);
        let line = self.kind == ShapeKind::Line;
        let painted = self.stroke.as_deref().is_some_and(paint) || (line && paint(&self.fill));
        if !painted {
            Some(if line {
                "it has no stroke or fill paint"
            } else {
                "there is no stroke"
            })
        } else if self.stroke_width.max_value() <= 0.0 {
            Some("stroke_width is 0")
        } else if matches!(self.dash.as_slice(), [on, off] if *on <= 0.0 && *off > 0.0) {
            Some("the dash on-length is 0")
        } else {
            None
        }
    }

    /// Why the shape can never be seen, if so: no fill with an area and no
    /// outline that draws. Trim is left out, as it is usually animated.
    pub fn shows_nothing(&self) -> Option<String> {
        let outline = self.outline_hidden()?;
        if self.kind == ShapeKind::Line {
            return Some(format!(
                "shows nothing: {outline}; a line needs a stroke (or fill) paint and stroke_width above 0"
            ));
        }
        let fill = if crate::paint::is_none(&self.fill) {
            "fill is none"
        } else if self.width.max_value() <= 0.0 || self.height.max_value() <= 0.0 {
            "width or height is 0"
        } else {
            return None;
        };
        Some(format!(
            "shows nothing: {fill} and {outline}; set a fill, or a stroke with stroke_width above 0"
        ))
    }

    fn paint_problems(&self) -> Vec<String> {
        let stroke = self.stroke.as_deref().map(|s| ("stroke", s));
        [("fill", self.fill.as_str())]
            .into_iter()
            .chain(stroke)
            .filter_map(|(what, s)| {
                crate::paint::Paint::check(s)
                    .err()
                    .map(|e| format!("{what} {e}"))
            })
            .collect()
    }

    fn geometry_problems(&self) -> Vec<String> {
        let (w, h) = (&self.width, &self.height);
        let dash_ok = match self.dash.as_slice() {
            [] => true,
            [on, off] => {
                on.is_finite() && off.is_finite() && *on >= 0.0 && *off >= 0.0 && on + off > 0.0
            }
            _ => false,
        };
        let checks = [
            (
                (3..=64).contains(&self.points),
                format!("points {} must be 3..=64", self.points),
            ),
            (
                (0.05..=1.0).contains(&self.inner),
                format!("inner {} must be 0.05..=1", self.inner),
            ),
            (
                w.min_value() >= 0.0 && h.min_value() >= 0.0,
                "width and height must not be negative".into(),
            ),
            (
                w.max_value() <= 16384.0 && h.max_value() <= 16384.0,
                "width and height must be at most 16384".into(),
            ),
            (
                self.radius.min_value() >= 0.0 && self.stroke_width.min_value() >= 0.0,
                "radius and stroke_width must not be negative".into(),
            ),
            (
                dash_ok,
                "dash must be [on, off] in pixels, both >= 0".into(),
            ),
            (
                self.feather.is_finite() && self.feather >= 0.0,
                "feather must be >= 0".into(),
            ),
        ];
        checks
            .into_iter()
            .filter(|(ok, _)| !ok)
            .map(|(_, e)| e)
            .collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn short_json_works() {
        let s: ShapeStyle = serde_json::from_str(r#"{"kind": "ellipse"}"#).unwrap();
        assert_eq!(s.kind, ShapeKind::Ellipse);
        assert_eq!(s.fill, "#ffffff");
        assert!(s.width.is_const(400.0));
        assert!(s.trim_end.is_const(1.0));
        assert!(s.problems().is_empty());
        // Defaults stay out of the saved file.
        assert_eq!(
            serde_json::to_string(&ShapeStyle::new(ShapeKind::Star)).unwrap(),
            r#"{"kind":"star","width":400.0,"height":400.0}"#
        );
    }

    #[test]
    fn names_and_aliases() {
        for k in ShapeKind::ALL {
            assert_eq!(ShapeKind::parse(k.name()), Some(k));
        }
        assert_eq!(ShapeKind::parse("Circle"), Some(ShapeKind::Ellipse));
        assert_eq!(ShapeKind::parse("box"), Some(ShapeKind::Rect));
        assert_eq!(ShapeKind::parse("blob"), None);
    }

    #[test]
    fn reports_problems() {
        let mut s = ShapeStyle::new(ShapeKind::Polygon);
        s.points = 2;
        s.fill = "pink".into();
        s.dash = vec![4.0];
        let p = s.problems();
        assert_eq!(p.len(), 3, "{p:?}");
    }

    #[test]
    fn every_animated_field_is_reachable() {
        let mut s = ShapeStyle::new(ShapeKind::Rect);
        for name in ShapeStyle::ANIMATED {
            s.anim_mut(name)
                .unwrap()
                .set_key(1.0, 2.0, Default::default());
        }
        assert!(s.anim_mut("points").is_none());
        assert!(s.anims_mut().iter().all(|a| a.is_animated()));
    }

    #[test]
    fn says_when_nothing_shows() {
        let mut s = ShapeStyle::new(ShapeKind::Rect);
        assert_eq!(s.shows_nothing(), None, "a white fill shows");
        s.fill = "none".into();
        let why = s.shows_nothing().unwrap();
        assert!(why.contains("fill is none and there is no stroke"), "{why}");
        s.stroke = Some("#ff0000".into());
        assert!(s.shows_nothing().unwrap().contains("stroke_width is 0"));
        s.stroke_width.set_key(1.0, 6.0, Default::default());
        assert_eq!(s.shows_nothing(), None, "a keyed stroke shows later");
        s.dash = vec![0.0, 10.0];
        assert!(s.shows_nothing().unwrap().contains("dash on-length"));

        let mut line = ShapeStyle::new(ShapeKind::Line);
        assert!(line.shows_nothing().unwrap().contains("stroke_width is 0"));
        line.stroke_width = Anim::Const(4.0);
        assert_eq!(line.shows_nothing(), None, "a line takes its fill paint");
        line.fill = "none".into();
        assert!(line.shows_nothing().unwrap().contains("no stroke or fill"));

        let mut flat = ShapeStyle::new(ShapeKind::Ellipse);
        flat.height = Anim::Const(0.0);
        assert!(flat.shows_nothing().unwrap().contains("width or height"));
        flat.stroke = Some("#ffffff".into());
        flat.stroke_width = Anim::Const(4.0);
        assert_eq!(flat.shows_nothing(), None, "a flat outline still shows");
    }
}
