//! Keyframe curves: named eases (out, back, easy_ease...) and cubic
//! Beziers like CSS.

use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

/// Curve from one keyframe to the next. JSON: a name (`"out"`,
/// `"easy_ease"`) or a cubic Bezier like CSS, `"bezier(0.33,0,0.67,1)"`.
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub enum Ease {
    #[default]
    Linear,
    In,
    Out,
    InOut,
    Hold,
    /// Overshoots a little before settling, for pop-in animations.
    Back,
    /// Sharp exponential curve, for speed ramps and whips.
    Expo,
    /// Lands and bounces like a dropped ball.
    Bounce,
    /// Overshoots and springs back and forth.
    Elastic,
    /// Soft start and end.
    Sine,
    /// Fast start, long smooth landing.
    Circ,
    /// After Effects' Easy Ease: leaves and lands on both keys softly.
    EasyEase,
    /// Cubic Bezier `[x1, y1, x2, y2]` like CSS `cubic-bezier`, x1 and x2 in
    /// 0..1; y outside 0..1 overshoots.
    Bezier([f64; 4]),
}

const EASY_EASE: [f64; 4] = [1.0 / 3.0, 0.0, 2.0 / 3.0, 1.0];

impl Ease {
    /// Every named curve with its JSON name.
    pub const NAMED: [(&'static str, Ease); 12] = [
        ("linear", Ease::Linear),
        ("in", Ease::In),
        ("out", Ease::Out),
        ("in_out", Ease::InOut),
        ("hold", Ease::Hold),
        ("back", Ease::Back),
        ("expo", Ease::Expo),
        ("bounce", Ease::Bounce),
        ("elastic", Ease::Elastic),
        ("sine", Ease::Sine),
        ("circ", Ease::Circ),
        ("easy_ease", Ease::EasyEase),
    ];

    pub fn is_linear(&self) -> bool {
        *self == Ease::Linear
    }

    /// JSON name: `out`, `easy_ease` or `bezier(x1,y1,x2,y2)`.
    pub fn name(&self) -> String {
        if let Ease::Bezier([a, b, c, d]) = self {
            return format!("bezier({a},{b},{c},{d})");
        }
        Ease::NAMED
            .iter()
            .find(|(_, e)| e == self)
            .map_or("linear", |(n, _)| n)
            .to_string()
    }

    /// Reads a name (`in-out` and `easy` work too) or a Bezier written as
    /// `bezier(a,b,c,d)`, `cubic-bezier(a,b,c,d)` or `a,b,c,d`.
    pub fn parse(s: &str) -> Option<Ease> {
        let raw: String = s
            .to_ascii_lowercase()
            .chars()
            .filter(|c| !c.is_whitespace())
            .collect();
        let name = raw.replace('-', "_");
        if name == "easy" {
            return Some(Ease::EasyEase);
        }
        if let Some((_, e)) = Ease::NAMED.iter().find(|(n, _)| *n == name) {
            return Some(*e);
        }
        let inner = ["cubic-bezier", "cubic_bezier", "bezier"]
            .iter()
            .find_map(|p| raw.strip_prefix(p))
            .unwrap_or(&raw)
            .trim_matches(|c| c == '(' || c == ')' || c == ':');
        let v: Vec<f64> = inner
            .split(',')
            .map(str::parse::<f64>)
            .collect::<Result<_, _>>()
            .ok()?;
        let [a, b, c, d] = <[f64; 4]>::try_from(v).ok()?;
        let ok = [a, b, c, d].iter().all(|v| v.is_finite())
            && (0.0..=1.0).contains(&a)
            && (0.0..=1.0).contains(&c);
        ok.then_some(Ease::Bezier([a, b, c, d]))
    }

    pub fn apply(self, x: f64) -> f64 {
        let x = x.clamp(0.0, 1.0);
        match self {
            Ease::EasyEase => bezier(EASY_EASE, x),
            Ease::Bezier(p) => bezier(p, x),
            Ease::Linear => x,
            Ease::In => x * x * x,
            Ease::Out => 1.0 - (1.0 - x).powi(3),
            Ease::InOut => {
                if x < 0.5 {
                    4.0 * x * x * x
                } else {
                    1.0 - (-2.0 * x + 2.0).powi(3) / 2.0
                }
            }
            Ease::Hold => 0.0,
            Ease::Back => {
                let c1 = 1.70158;
                let c3 = c1 + 1.0;
                1.0 + c3 * (x - 1.0).powi(3) + c1 * (x - 1.0).powi(2)
            }
            Ease::Expo => {
                if x <= 0.0 {
                    0.0
                } else if x >= 1.0 {
                    1.0
                } else if x < 0.5 {
                    2f64.powf(20.0 * x - 10.0) / 2.0
                } else {
                    (2.0 - 2f64.powf(-20.0 * x + 10.0)) / 2.0
                }
            }
            Ease::Bounce => bounce_out(x),
            Ease::Elastic => {
                if x <= 0.0 || x >= 1.0 {
                    x
                } else {
                    let c4 = std::f64::consts::TAU / 3.0;
                    2f64.powf(-10.0 * x) * ((x * 10.0 - 0.75) * c4).sin() + 1.0
                }
            }
            Ease::Sine => -((std::f64::consts::PI * x).cos() - 1.0) / 2.0,
            Ease::Circ => (1.0 - (x - 1.0).powi(2)).sqrt(),
        }
    }
}

/// y of a CSS-style cubic Bezier at x: Newton steps, bisection as fallback.
fn bezier([x1, y1, x2, y2]: [f64; 4], x: f64) -> f64 {
    let cx = 3.0 * x1;
    let bx = 3.0 * (x2 - x1) - cx;
    let ax = 1.0 - cx - bx;
    let cy = 3.0 * y1;
    let by = 3.0 * (y2 - y1) - cy;
    let ay = 1.0 - cy - by;
    let fx = |s: f64| ((ax * s + bx) * s + cx) * s;
    let fy = |s: f64| ((ay * s + by) * s + cy) * s;
    let mut s = x;
    for _ in 0..8 {
        let e = fx(s) - x;
        if e.abs() < 1e-7 {
            return fy(s);
        }
        let d = (3.0 * ax * s + 2.0 * bx) * s + cx;
        if d.abs() < 1e-6 || !(0.0..=1.0).contains(&s) {
            break;
        }
        s -= e / d;
    }
    let (mut lo, mut hi) = (0.0, 1.0);
    s = x;
    for _ in 0..50 {
        let v = fx(s);
        if (v - x).abs() < 1e-7 {
            break;
        }
        if v < x {
            lo = s;
        } else {
            hi = s;
        }
        s = (lo + hi) / 2.0;
    }
    fy(s)
}

impl Serialize for Ease {
    fn serialize<S: serde::Serializer>(&self, s: S) -> Result<S::Ok, S::Error> {
        s.serialize_str(&self.name())
    }
}

impl<'de> Deserialize<'de> for Ease {
    fn deserialize<D: serde::Deserializer<'de>>(d: D) -> Result<Self, D::Error> {
        let s = String::deserialize(d)?;
        Ease::parse(&s).ok_or_else(|| {
            let names: Vec<&str> = Ease::NAMED.iter().map(|(n, _)| *n).collect();
            serde::de::Error::custom(format!(
                "unknown ease '{s}': use {} or bezier(x1,y1,x2,y2)",
                names.join(", ")
            ))
        })
    }
}

impl JsonSchema for Ease {
    fn schema_name() -> std::borrow::Cow<'static, str> {
        "Ease".into()
    }

    fn json_schema(_: &mut schemars::SchemaGenerator) -> schemars::Schema {
        schemars::json_schema!({
            "type": "string",
            "description": "linear, in, out, in_out, hold, back, expo, bounce, elastic, sine, circ, easy_ease, or a cubic Bezier bezier(x1,y1,x2,y2) like CSS"
        })
    }
}

fn bounce_out(x: f64) -> f64 {
    let (n, d) = (7.5625, 2.75);
    if x < 1.0 / d {
        n * x * x
    } else if x < 2.0 / d {
        let x = x - 1.5 / d;
        n * x * x + 0.75
    } else if x < 2.5 / d {
        let x = x - 2.25 / d;
        n * x * x + 0.9375
    } else {
        let x = x - 2.625 / d;
        n * x * x + 0.984375
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn bezier_curves_hit_known_points() {
        let lin = Ease::Bezier([0.0, 0.0, 1.0, 1.0]);
        let io = Ease::Bezier([0.42, 0.0, 0.58, 1.0]);
        for i in 0..=20 {
            let x = i as f64 / 20.0;
            assert!((lin.apply(x) - x).abs() < 1e-6);
            assert!((io.apply(x) + io.apply(1.0 - x) - 1.0).abs() < 1e-6);
        }
        let e = Ease::EasyEase;
        assert_eq!(e.apply(0.0), 0.0);
        assert!((e.apply(1.0) - 1.0).abs() < 1e-9);
        let mut last = 0.0;
        for i in 1..=100 {
            let y = e.apply(i as f64 / 100.0);
            assert!(y >= last, "easy ease goes back at {i}");
            last = y;
        }
        assert!(e.apply(0.1) < 0.05, "easy ease leaves slowly");
        assert!(e.apply(0.9) > 0.95, "easy ease lands slowly");
        assert!(Ease::Bezier([0.3, 0.0, 0.2, 1.6]).apply(0.7) > 1.0);
        assert!(Ease::Bezier([0.6, -0.28, 0.74, 0.05]).apply(0.2) < 0.0);
    }

    #[test]
    fn eases_read_and_write_as_text() {
        for (n, e) in Ease::NAMED {
            let j = serde_json::to_value(e).unwrap();
            assert_eq!(j, json!(n));
            assert_eq!(serde_json::from_value::<Ease>(j).unwrap(), e);
        }
        let b = Ease::parse("cubic-bezier(0.25, 0.1, 0.25, 1)").unwrap();
        assert_eq!(b, Ease::Bezier([0.25, 0.1, 0.25, 1.0]));
        assert_eq!(
            serde_json::to_value(b).unwrap(),
            json!("bezier(0.25,0.1,0.25,1)")
        );
        assert_eq!(
            Ease::parse("0.6,-0.28,0.74,0.05"),
            Some(Ease::Bezier([0.6, -0.28, 0.74, 0.05]))
        );
        assert_eq!(Ease::parse("In-Out"), Some(Ease::InOut));
        assert_eq!(Ease::parse("easy"), Some(Ease::EasyEase));
        assert_eq!(Ease::parse("bezier(1.5,0,0.5,1)"), None);
        assert_eq!(Ease::parse("wobble"), None);
        let err = serde_json::from_value::<Ease>(json!("wobble")).unwrap_err();
        assert!(err.to_string().contains("bezier("));
    }
}
