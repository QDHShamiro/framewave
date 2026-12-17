//! Fill paint for shapes and text: a solid colour or a gradient, written as
//! one short string so people and AI agents can type it.
//!
//! - `#rgb`, `#rrggbb`, `#rrggbbaa`: solid colour
//! - `linear(#from, #to)` or `linear(#from, #to, deg)`: 0 = left to right,
//!   90 = top to bottom (default 0)
//! - `radial(#from, #to)`: centre to edge
//! - `none` or an empty string: nothing

use crate::validate::parse_color;

#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Paint {
    Solid([f32; 4]),
    Linear {
        from: [f32; 4],
        to: [f32; 4],
        angle: f32,
    },
    Radial {
        from: [f32; 4],
        to: [f32; 4],
    },
}

/// True when the string means "no paint" (`none` or empty).
pub fn is_none(s: &str) -> bool {
    let s = s.trim();
    s.is_empty() || s.eq_ignore_ascii_case("none")
}

impl Paint {
    /// Parses a paint string. `None` for `none`/empty and for bad input;
    /// use [`Paint::check`] to tell the two apart.
    pub fn parse(s: &str) -> Option<Paint> {
        let s = s.trim();
        if is_none(s) {
            return None;
        }
        if let Some(c) = parse_color(s) {
            return Some(Paint::Solid(c));
        }
        let (name, rest) = s.split_once('(')?;
        let inner = rest.trim_end().strip_suffix(')')?;
        let parts: Vec<&str> = inner.split(',').map(str::trim).collect();
        match (name.trim().to_ascii_lowercase().as_str(), parts.as_slice()) {
            ("linear", [a, b]) => Some(Paint::Linear {
                from: parse_color(a)?,
                to: parse_color(b)?,
                angle: 0.0,
            }),
            ("linear", [a, b, deg]) => {
                let angle: f32 = deg.trim_end_matches("deg").trim().parse().ok()?;
                angle.is_finite().then_some(Paint::Linear {
                    from: parse_color(a)?,
                    to: parse_color(b)?,
                    angle,
                })
            }
            ("radial", [a, b]) => Some(Paint::Radial {
                from: parse_color(a)?,
                to: parse_color(b)?,
            }),
            _ => None,
        }
    }

    /// `Ok(None)` for "no paint", `Ok(Some)` for a paint, `Err` with a
    /// message an AI agent can act on for anything else.
    pub fn check(s: &str) -> Result<Option<Paint>, String> {
        if is_none(s) {
            return Ok(None);
        }
        Paint::parse(s).map(Some).ok_or_else(|| {
            format!(
                "'{s}' is not a paint: use #rrggbb(aa), linear(#a,#b,deg), radial(#a,#b) or none"
            )
        })
    }

    /// Premultiplied colour at `(u, v)`, both 0..1 across the painted box.
    /// Gradients mix premultiplied colours, so fading to a transparent
    /// colour never darkens.
    pub fn at(&self, u: f32, v: f32) -> [f32; 4] {
        match *self {
            Paint::Solid(c) => premul(c),
            Paint::Linear { from, to, angle } => {
                mix(premul(from), premul(to), linear_k(angle, u, v))
            }
            Paint::Radial { from, to } => {
                let (du, dv) = (u - 0.5, v - 0.5);
                let k = ((du * du + dv * dv).sqrt() * 2.0).clamp(0.0, 1.0);
                mix(premul(from), premul(to), k)
            }
        }
    }

    /// Packed for a shader uniform: `[kind, angle_deg, 0, 0]`, then `from`
    /// and `to` as straight RGBA. kind 0 = solid (only `from` is used),
    /// 1 = linear, 2 = radial.
    pub fn gpu(&self) -> [[f32; 4]; 3] {
        match *self {
            Paint::Solid(c) => [[0.0; 4], c, c],
            Paint::Linear { from, to, angle } => [[1.0, angle, 0.0, 0.0], from, to],
            Paint::Radial { from, to } => [[2.0, 0.0, 0.0, 0.0], from, to],
        }
    }
}

/// Position along a linear gradient: the box corners that lie furthest
/// back and forward along the direction map to 0 and 1, like CSS.
pub fn linear_k(angle_deg: f32, u: f32, v: f32) -> f32 {
    let (s, c) = angle_deg.to_radians().sin_cos();
    let half = 0.5 * (c.abs() + s.abs());
    (((u - 0.5) * c + (v - 0.5) * s) / half.max(1e-6) * 0.5 + 0.5).clamp(0.0, 1.0)
}

fn premul([r, g, b, a]: [f32; 4]) -> [f32; 4] {
    [r * a, g * a, b * a, a]
}

fn mix(a: [f32; 4], b: [f32; 4], k: f32) -> [f32; 4] {
    std::array::from_fn(|i| a[i] + (b[i] - a[i]) * k)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_all_forms() {
        assert_eq!(Paint::parse("#fff"), Some(Paint::Solid([1.0; 4])));
        assert!(matches!(
            Paint::parse("linear(#000, #fff)"),
            Some(Paint::Linear { angle, .. }) if angle == 0.0
        ));
        assert!(matches!(
            Paint::parse(" LINEAR(#000,#ffffff80, 90deg) "),
            Some(Paint::Linear { angle, .. }) if angle == 90.0
        ));
        assert!(matches!(
            Paint::parse("radial(#f00,#00f)"),
            Some(Paint::Radial { .. })
        ));
        for bad in [
            "red",
            "linear(#000)",
            "linear(#000,#fff,x)",
            "radial(#000,#fff,3)",
            "linear(#000,#fff",
        ] {
            assert_eq!(Paint::parse(bad), None, "{bad}");
            assert!(Paint::check(bad).is_err(), "{bad}");
        }
        assert_eq!(Paint::check("none"), Ok(None));
        assert_eq!(Paint::check(""), Ok(None));
    }

    #[test]
    fn gradients_run_corner_to_corner() {
        let p = Paint::parse("linear(#000000,#ffffff)").unwrap();
        assert_eq!(p.at(0.0, 0.5)[0], 0.0);
        assert_eq!(p.at(1.0, 0.5)[0], 1.0);
        assert!((p.at(0.5, 0.2)[0] - 0.5).abs() < 1e-6);
        let d = Paint::parse("linear(#000000,#ffffff,45)").unwrap();
        assert_eq!(d.at(0.0, 0.0)[0], 0.0);
        assert_eq!(d.at(1.0, 1.0)[0], 1.0);
        let down = Paint::parse("linear(#000000,#ffffff,90)").unwrap();
        assert_eq!(down.at(0.3, 0.0)[0], 0.0);
        assert_eq!(down.at(0.3, 1.0)[0], 1.0);
        let r = Paint::parse("radial(#ffffff,#000000)").unwrap();
        assert_eq!(r.at(0.5, 0.5)[0], 1.0);
        assert_eq!(r.at(1.0, 0.5)[0], 0.0);
    }

    #[test]
    fn fades_to_transparent_without_darkening() {
        let p = Paint::parse("linear(#ff0000,#00000000)").unwrap();
        let mid = p.at(0.5, 0.5);
        assert!((mid[3] - 0.5).abs() < 1e-6);
        // Straight colour stays pure red all the way.
        assert!((mid[0] / mid[3] - 1.0).abs() < 1e-6);
    }
}
