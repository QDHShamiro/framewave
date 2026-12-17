//! Speed ramp presets (CapCut "curve" speed): a speed curve over the whole
//! clip, built from a few keys. `strength` 1 = the usual look; 0 = no change.

use crate::anim::{Anim, Ease, Key};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum Ramp {
    /// Fast, slow in the middle, fast again.
    Montage,
    /// Normal, a slow-motion moment in the middle, normal.
    Hero,
    /// Normal, very slow in the middle, normal (stronger than hero).
    Bullet,
    /// Starts fast and lands at normal speed.
    FlashIn,
    /// Normal speed that shoots away at the end.
    FlashOut,
    /// Gets faster and faster.
    SpeedUp,
    /// Gets slower and slower.
    SlowDown,
    /// Normal, a short fast burst in the middle, normal again.
    JumpCut,
}

impl Ramp {
    pub const ALL: [Ramp; 8] = [
        Ramp::Montage,
        Ramp::Hero,
        Ramp::Bullet,
        Ramp::FlashIn,
        Ramp::FlashOut,
        Ramp::SpeedUp,
        Ramp::SlowDown,
        Ramp::JumpCut,
    ];

    /// Curve shape as (fraction of the clip, speed, ease to the next key).
    fn shape(self, strength: f64) -> Vec<(f64, f64, Ease)> {
        let a = strength.clamp(0.0, 3.0);
        let fast = 1.0 + 2.0 * a;
        let slow = 1.0 / (1.0 + 2.0 * a);
        let slower = 1.0 / (1.0 + 4.0 * a);
        use Ease::*;
        match self {
            Ramp::Montage => vec![
                (0.0, fast, InOut),
                (0.42, slow, Linear),
                (0.58, slow, InOut),
                (1.0, fast, Linear),
            ],
            Ramp::Hero => vec![
                (0.0, 1.0, Linear),
                (0.3, 1.0, InOut),
                (0.42, slow, Linear),
                (0.62, slow, InOut),
                (0.74, 1.0, Linear),
                (1.0, 1.0, Linear),
            ],
            Ramp::Bullet => vec![
                (0.0, 1.0, Linear),
                (0.25, 1.0, Out),
                (0.38, slower, Linear),
                (0.68, slower, In),
                (0.8, 1.0, Linear),
                (1.0, 1.0, Linear),
            ],
            Ramp::FlashIn => vec![(0.0, fast, Out), (0.3, 1.0, Linear), (1.0, 1.0, Linear)],
            Ramp::FlashOut => vec![(0.0, 1.0, Linear), (0.7, 1.0, In), (1.0, fast, Linear)],
            Ramp::SpeedUp => vec![(0.0, 1.0, In), (1.0, fast, Linear)],
            Ramp::SlowDown => vec![(0.0, 1.0, Out), (1.0, slow, Linear)],
            Ramp::JumpCut => vec![
                (0.0, 1.0, Linear),
                (0.4, 1.0, In),
                (0.5, 1.0 + 4.0 * a, Out),
                (0.6, 1.0, Linear),
                (1.0, 1.0, Linear),
            ],
        }
    }

    /// Speed keys for a clip of `len` seconds, scaled by `base` (the clip's
    /// speed before, so a 2x clip ramps around 2x).
    pub fn keys(self, len: f64, base: f64, strength: f64) -> Anim {
        Anim::Keys(
            self.shape(strength)
                .into_iter()
                .map(|(f, v, ease)| Key {
                    t: f * len,
                    v: v * base,
                    ease,
                })
                .collect(),
        )
    }

    /// Average speed of the curve (relative to `base`): how much source a
    /// clip of length `len` uses is `len * base * mean`.
    pub fn mean(self, strength: f64) -> f64 {
        self.keys(1.0, 1.0, strength).integral(1.0)
    }
}

/// New speed curve and length so the clip still shows the same part of its
/// source (CapCut keeps the content and changes the length).
pub fn ramp_keep_source(old: &Anim, len: f64, ramp: Ramp, strength: f64) -> (Anim, f64) {
    let used = old.integral(len);
    let base = old.at(0.0).max(0.01);
    let new_len = (used / (base * ramp.mean(strength))).max(0.05);
    (ramp.keys(new_len, base, strength), new_len)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn montage_is_fast_slow_fast() {
        let a = Ramp::Montage.keys(10.0, 1.0, 1.0);
        assert!(a.at(0.0) > 2.5);
        assert!(a.at(5.0) < 0.5);
        assert!(a.at(10.0) > 2.5);
    }

    #[test]
    fn hero_slows_only_in_the_middle() {
        let a = Ramp::Hero.keys(4.0, 1.0, 1.0);
        assert_eq!(a.at(0.5), 1.0);
        assert!(a.at(2.0) < 0.5);
        assert_eq!(a.at(3.9), 1.0);
    }

    #[test]
    fn zero_strength_changes_nothing() {
        for r in Ramp::ALL {
            let a = r.keys(3.0, 1.0, 0.0);
            for i in 0..=30 {
                assert!((a.at(i as f64 * 0.1) - 1.0).abs() < 1e-9, "{r:?}");
            }
        }
    }

    #[test]
    fn keep_source_uses_the_same_footage() {
        let old = Anim::Const(1.0);
        for r in Ramp::ALL {
            let (speed, len) = ramp_keep_source(&old, 6.0, r, 1.0);
            assert!((speed.integral(len) - 6.0).abs() < 0.01, "{r:?}");
            assert!(speed.at(0.0) > 0.0);
        }
        // Slow motion makes the clip longer, speeding up makes it shorter.
        assert!(ramp_keep_source(&old, 6.0, Ramp::Bullet, 1.0).1 > 6.0);
        assert!(ramp_keep_source(&old, 6.0, Ramp::SpeedUp, 1.0).1 < 6.0);
    }

    #[test]
    fn base_speed_carries_over() {
        let (speed, len) = ramp_keep_source(&Anim::Const(2.0), 4.0, Ramp::Hero, 1.0);
        assert_eq!(speed.at(0.0), 2.0);
        assert!((speed.integral(len) - 8.0).abs() < 0.02);
    }

    #[test]
    fn jump_cut_bursts_in_the_middle() {
        let a = Ramp::JumpCut.keys(2.0, 1.0, 1.0);
        assert!((a.at(0.2) - 1.0).abs() < 1e-9);
        assert!(a.at(1.0) > 4.0);
        assert!((a.at(1.8) - 1.0).abs() < 1e-9);
    }
}
