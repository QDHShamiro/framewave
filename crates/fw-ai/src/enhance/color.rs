//! `color auto`: white balance, levels and saturation as params of the
//! `levels` plugin.

use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

use super::Analysis;
use crate::round;

/// Mid-tone chroma under which footage looks dull and gets a little
/// saturation (black and white footage, under 0.01, is left alone).
pub const LOW_SATURATION: f64 = 0.04;

/// Params of the `levels` plugin.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct Levels {
    pub black: f64,
    pub white: f64,
    pub gamma: f64,
    pub red: f64,
    pub green: f64,
    pub blue: f64,
    pub saturation: f64,
}

impl Default for Levels {
    fn default() -> Levels {
        Levels {
            black: 0.0,
            white: 1.0,
            gamma: 1.0,
            red: 1.0,
            green: 1.0,
            blue: 1.0,
            saturation: 1.0,
        }
    }
}

/// Levels for `color auto`: grey-world white balance at half strength
/// (+-10 % at most, none for strong casts, which are usually intended),
/// black and white points half way to the 0.5 % / 99.5 % luma (black
/// <= 0.03, white >= 0.9), a gamma lift up to 1.15 for an underexposed shot and
/// 5..10 % saturation for dull footage. None when the picture is fine.
pub fn auto_levels(a: &Analysis) -> (Option<Levels>, String) {
    let mut l = Levels::default();
    let mut why = Vec::new();
    let off = a.cast.iter().map(|g| (g - 1.0).abs()).fold(0.0, f64::max);
    if off > 0.3 {
        why.push(format!(
            "cast {:.2}/{:.2}/{:.2} looks intended",
            a.cast[0], a.cast[1], a.cast[2]
        ));
    } else {
        let g = a
            .cast
            .map(|g| round((1.0 + 0.5 * (g - 1.0)).clamp(0.9, 1.1)));
        if g.iter().any(|g| (g - 1.0).abs() >= 0.02) {
            [l.red, l.green, l.blue] = g;
            why.push(format!("white balance {:.2}/{:.2}/{:.2}", g[0], g[1], g[2]));
        }
    }
    let [lo, mid, hi] = a.exposure;
    // Half way to the measured ends: more depth, while a grade with
    // lifted blacks or soft highlights keeps some of its look.
    if lo >= 0.02 || hi <= 0.96 {
        l.black = round((lo / 2.0).min(0.03));
        l.white = round((1.0 - (1.0 - hi) / 2.0).max(0.9));
        why.push(format!(
            "levels {lo:.2}..{hi:.2} -> {:.2}..{:.2}",
            l.black, l.white
        ));
    }
    if hi < 0.7 && mid < 0.25 {
        l.gamma = round(1.0 + (0.25 - mid).clamp(0.0, 0.15));
        why.push(format!(
            "underexposed (mid {mid:.2}) -> gamma {:.2}",
            l.gamma
        ));
    }
    let s = a.saturation;
    if (0.01..LOW_SATURATION).contains(&s) {
        l.saturation =
            round(1.05 + 0.05 * ((LOW_SATURATION - s) / (LOW_SATURATION / 2.0)).min(1.0));
        why.push(format!(
            "dull (chroma {s:.3}) -> saturation {:.2}",
            l.saturation
        ));
    }
    if l == Levels::default() {
        let reason = why
            .pop()
            .unwrap_or_else(|| "colour and exposure look fine".into());
        return (None, reason);
    }
    (Some(l), why.join(", "))
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A well exposed, neutral shot.
    fn shot() -> Analysis {
        Analysis {
            exposure: [0.0, 0.45, 1.0],
            cast: [1.0; 3],
            saturation: 0.08,
            ..Default::default()
        }
    }

    #[test]
    fn color_is_subtle() {
        let warm = Analysis {
            cast: [0.84, 1.0, 1.24],
            exposure: [0.06, 0.4, 0.9],
            saturation: 0.02,
            ..shot()
        };
        let (l, why) = auto_levels(&warm);
        let l = l.unwrap();
        assert_eq!((l.red, l.green, l.blue), (0.92, 1.0, 1.1), "{why}");
        assert_eq!((l.black, l.white), (0.03, 0.95), "half way to 0.06..0.9");
        assert_eq!(l.saturation, 1.1);
        // A strong cast (candle light, a stylised grade) is left alone.
        let candle = Analysis {
            cast: [0.6, 1.0, 1.8],
            ..shot()
        };
        assert_eq!(auto_levels(&candle).0, None);
        // Black and white footage stays black and white.
        let bw = Analysis {
            saturation: 0.002,
            ..shot()
        };
        assert_eq!(auto_levels(&bw).0, None);
    }
}
