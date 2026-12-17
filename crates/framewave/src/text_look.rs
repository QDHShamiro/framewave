//! The look options of the text tool, read from short strings so the CLI
//! and MCP take the same text: gradient fill, drop shadow and glow.

use anyhow::{Result, anyhow};
use fw_core::{Paint, TextGlow, TextShadow, parse_color};

/// Largest shadow offset, shadow blur and glow radius in pixels; the
/// renderer draws no more.
const MAX_PX: f64 = 200.0;

/// Strongest glow (4 = neon).
const MAX_STRENGTH: f64 = 4.0;

/// `fill`: a paint for the letters, or `None` for `none` (plain colour).
pub fn fill(v: &str) -> Result<Option<String>> {
    match Paint::check(v) {
        Ok(p) => Ok(p.map(|_| v.trim().to_string())),
        Err(e) => Err(anyhow!("fill {e}")),
    }
}

/// `shadow`: `COLOR,X,Y,BLUR` in pixels. Empty is the default shadow,
/// parts left off or empty keep its values, `none` is no shadow.
pub fn shadow(v: &str) -> Result<Option<TextShadow>> {
    let d = TextShadow::default();
    let form = "COLOR,X,Y,BLUR in pixels like #000000b3,0,6,12";
    let px = (-MAX_PX, MAX_PX);
    let ranges = [px, px, (0.0, MAX_PX)];
    let read = parts(v, "shadow", form, (&d.color, [d.x, d.y, d.blur]), ranges)?;
    Ok(read.map(|(color, [x, y, blur])| TextShadow { color, x, y, blur }))
}

/// `glow`: `COLOR,RADIUS,STRENGTH`, radius in pixels, strength 1 = normal
/// up to 4 for neon. Empty is the default glow, parts left off or empty
/// keep its values, `none` is no glow.
pub fn glow(v: &str) -> Result<Option<TextGlow>> {
    let d = TextGlow::default();
    let form = "COLOR,RADIUS,STRENGTH like #ffffff,24,1 (strength up to 4 for neon)";
    let ranges = [(0.0, MAX_PX), (0.0, MAX_STRENGTH)];
    let read = parts(v, "glow", form, (&d.color, [d.radius, d.strength]), ranges)?;
    Ok(read.map(|(color, [radius, strength])| TextGlow {
        color,
        radius,
        strength,
    }))
}

/// Reads `COLOR,n,...` into a colour and `N` numbers, each within its
/// range. Missing or empty parts keep `def`; `none` gives `None`.
fn parts<const N: usize>(
    v: &str,
    what: &str,
    form: &str,
    def: (&str, [f64; N]),
    ranges: [(f64, f64); N],
) -> Result<Option<(String, [f64; N])>> {
    let v = v.trim();
    if v.eq_ignore_ascii_case("none") {
        return Ok(None);
    }
    let bad = |why: String| {
        anyhow!(
            "{what} '{v}': {why}. Use {form}; leave parts off to keep the default, or give no value for the default {what}"
        )
    };
    let mut it = v.split(',').map(str::trim);
    let color = match it.next().unwrap_or("") {
        "" => def.0.to_string(),
        c if parse_color(c).is_some() => c.to_string(),
        c => return Err(bad(format!("colour '{c}' is not #rrggbb or #rrggbbaa"))),
    };
    let mut nums = def.1;
    for (i, part) in it.enumerate() {
        let Some(&(lo, hi)) = ranges.get(i) else {
            return Err(bad(format!("too many parts, at most {}", N + 1)));
        };
        if part.is_empty() {
            continue;
        }
        match part.parse::<f64>() {
            Ok(n) if (lo..=hi).contains(&n) => nums[i] = n,
            _ => return Err(bad(format!("'{part}' is not a number from {lo} to {hi}"))),
        }
    }
    Ok(Some((color, nums)))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn shadow_takes_any_leading_parts() {
        assert_eq!(shadow("").unwrap(), Some(TextShadow::default()));
        assert_eq!(shadow(" none ").unwrap(), None);
        let s = shadow("#ff0000, -4 ,10").unwrap().unwrap();
        assert_eq!(
            (s.color.as_str(), s.x, s.y, s.blur),
            ("#ff0000", -4.0, 10.0, 12.0)
        );
        let s = shadow(",,,30").unwrap().unwrap();
        assert_eq!((s.color, s.y, s.blur), ("#000000b3".into(), 6.0, 30.0));
    }

    #[test]
    fn glow_takes_any_leading_parts() {
        assert_eq!(glow("").unwrap(), Some(TextGlow::default()));
        let g = glow("#00ffff,40").unwrap().unwrap();
        assert_eq!(
            (g.color.as_str(), g.radius, g.strength),
            ("#00ffff", 40.0, 1.0)
        );
        assert_eq!(glow("#fff,10,4").unwrap().unwrap().strength, 4.0);
    }

    #[test]
    fn bad_values_name_themselves_and_the_form() {
        let err = |r: Result<Option<TextShadow>>| r.unwrap_err().to_string();
        let e = err(shadow("red,0,6,12"));
        assert!(e.contains("'red'") && e.contains("COLOR,X,Y,BLUR"), "{e}");
        let e = err(shadow("#000,0,6,12,1"));
        assert!(e.contains("too many parts"), "{e}");
        let e = err(shadow("#000,0,999"));
        assert!(e.contains("'999'") && e.contains("-200 to 200"), "{e}");
        let e = err(shadow("#000,0,6,NaN"));
        assert!(e.contains("'NaN'"), "{e}");
        let e = glow("#fff,24,9").unwrap_err().to_string();
        assert!(e.contains("'9'") && e.contains("0 to 4"), "{e}");
        assert!(e.contains("COLOR,RADIUS,STRENGTH"), "{e}");
        let e = fill("linear(red,blue)").unwrap_err().to_string();
        assert!(
            e.contains("'linear(red,blue)'") && e.contains("radial("),
            "{e}"
        );
    }

    #[test]
    fn fill_keeps_paints_and_drops_none() {
        let paint = "linear(#ff0000,#0000ff,90)";
        assert_eq!(fill(paint).unwrap().as_deref(), Some(paint));
        assert_eq!(fill(" #00ff00 ").unwrap().as_deref(), Some("#00ff00"));
        assert_eq!(fill("none").unwrap(), None);
    }
}
