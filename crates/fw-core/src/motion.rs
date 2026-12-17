//! Ready-made animations, like CapCut's In / Out / Loop presets and the
//! per-word text animations of social-media captions. Everything here is a
//! pure function of time, so preview and export always agree.

use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

use crate::anim::Ease;

/// How a clip comes in or goes out.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum Motion {
    Fade,
    /// Grows from small with a little overshoot.
    Pop,
    ZoomIn,
    ZoomOut,
    /// Moves to the left (comes in from the right, goes out to the left).
    SlideLeft,
    SlideRight,
    SlideUp,
    SlideDown,
    /// Fast slide with motion blur.
    Whip,
    Spin,
    /// Falls in from above and bounces.
    Drop,
    /// Rises a little while fading, like film titles.
    Rise,
    Blur,
    /// Swings in like a sign on a hinge.
    Swing,
    /// Reveals left to right.
    WipeRight,
    WipeLeft,
    WipeUp,
    WipeDown,
}

impl Motion {
    pub const ALL: [Motion; 18] = [
        Motion::Fade,
        Motion::Pop,
        Motion::ZoomIn,
        Motion::ZoomOut,
        Motion::SlideLeft,
        Motion::SlideRight,
        Motion::SlideUp,
        Motion::SlideDown,
        Motion::Whip,
        Motion::Spin,
        Motion::Drop,
        Motion::Rise,
        Motion::Blur,
        Motion::Swing,
        Motion::WipeRight,
        Motion::WipeLeft,
        Motion::WipeUp,
        Motion::WipeDown,
    ];
}

/// A movement that repeats for the whole clip.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum Loop {
    Pulse,
    Heartbeat,
    Float,
    Swing,
    Wiggle,
    Shake,
    Flicker,
    Spin,
}

impl Loop {
    pub const ALL: [Loop; 8] = [
        Loop::Pulse,
        Loop::Heartbeat,
        Loop::Float,
        Loop::Swing,
        Loop::Wiggle,
        Loop::Shake,
        Loop::Flicker,
        Loop::Spin,
    ];
}

fn half() -> f64 {
    0.5
}
fn one() -> f64 {
    1.0
}
fn is_one(v: &f64) -> bool {
    *v == 1.0
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct Step {
    pub preset: Motion,
    /// Seconds.
    #[serde(default = "half")]
    pub duration: f64,
    /// Strength, 1 = normal.
    #[serde(default = "one", skip_serializing_if = "is_one")]
    pub amount: f64,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct LoopStep {
    pub preset: Loop,
    /// Seconds per cycle.
    #[serde(default = "one")]
    pub period: f64,
    /// Strength, 1 = normal.
    #[serde(default = "one", skip_serializing_if = "is_one")]
    pub amount: f64,
}

/// In / out / loop animation of a clip. They stack on top of the clip's own
/// transform and keyframes.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct Animate {
    #[serde(rename = "in", default, skip_serializing_if = "Option::is_none")]
    pub enter: Option<Step>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub out: Option<Step>,
    #[serde(rename = "loop", default, skip_serializing_if = "Option::is_none")]
    pub repeat: Option<LoopStep>,
}

/// Offsets on top of a clip's transform. `dx`/`dy` are fractions of the
/// canvas size, `blur` is in canvas pixels, `crop` like `Transform::crop`.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Pose {
    pub dx: f64,
    pub dy: f64,
    pub scale: f64,
    pub rot: f64,
    pub opacity: f64,
    pub blur: f64,
    pub crop: [f64; 4],
}

impl Pose {
    pub const REST: Pose = Pose {
        dx: 0.0,
        dy: 0.0,
        scale: 1.0,
        rot: 0.0,
        opacity: 1.0,
        blur: 0.0,
        crop: [0.0; 4],
    };

    pub fn is_rest(&self) -> bool {
        *self == Pose::REST
    }

    fn then(self, o: Pose) -> Pose {
        Pose {
            dx: self.dx + o.dx,
            dy: self.dy + o.dy,
            scale: self.scale * o.scale,
            rot: self.rot + o.rot,
            opacity: self.opacity * o.opacity,
            blur: self.blur.max(o.blur),
            crop: [0, 1, 2, 3].map(|i| self.crop[i].max(o.crop[i])),
        }
    }
}

/// Pose while coming in: `p` goes 0 (start) → 1 (fully in).
pub fn enter_pose(m: Motion, p: f64, amount: f64) -> Pose {
    let p = p.clamp(0.0, 1.0);
    let a = amount;
    let e = |ease: Ease| ease.apply(p);
    let r = Pose::REST;
    let soon = (p * 4.0).min(1.0);
    match m {
        Motion::Fade => Pose {
            opacity: e(Ease::Sine),
            ..r
        },
        Motion::Pop => Pose {
            scale: 1.0 - 0.7 * a * (1.0 - e(Ease::Back)),
            opacity: soon,
            ..r
        },
        Motion::ZoomIn => Pose {
            scale: 1.0 - 0.4 * a * (1.0 - e(Ease::Out)),
            opacity: e(Ease::Out),
            ..r
        },
        Motion::ZoomOut => Pose {
            scale: 1.0 + 0.5 * a * (1.0 - e(Ease::Out)),
            opacity: e(Ease::Out),
            ..r
        },
        Motion::SlideLeft => Pose {
            dx: a * (1.0 - e(Ease::Expo)),
            ..r
        },
        Motion::SlideRight => Pose {
            dx: -a * (1.0 - e(Ease::Expo)),
            ..r
        },
        Motion::SlideUp => Pose {
            dy: a * (1.0 - e(Ease::Expo)),
            ..r
        },
        Motion::SlideDown => Pose {
            dy: -a * (1.0 - e(Ease::Expo)),
            ..r
        },
        Motion::Whip => {
            let k = 1.0 - e(Ease::Expo);
            Pose {
                dx: 0.6 * a * k,
                blur: 40.0 * a * k,
                ..r
            }
        }
        Motion::Spin => Pose {
            rot: -180.0 * a * (1.0 - e(Ease::Out)),
            scale: 0.5 + 0.5 * e(Ease::Out),
            opacity: e(Ease::Out),
            ..r
        },
        Motion::Drop => Pose {
            dy: -0.5 * a * (1.0 - e(Ease::Bounce)),
            opacity: soon,
            ..r
        },
        Motion::Rise => Pose {
            dy: 0.08 * a * (1.0 - e(Ease::Out)),
            opacity: e(Ease::Sine),
            ..r
        },
        Motion::Blur => Pose {
            blur: 40.0 * a * (1.0 - e(Ease::Out)),
            opacity: e(Ease::Out),
            ..r
        },
        Motion::Swing => Pose {
            rot: -30.0 * a * (1.0 - e(Ease::Elastic)),
            opacity: soon,
            ..r
        },
        Motion::WipeRight => wipe(2, 1.0 - e(Ease::InOut)),
        Motion::WipeLeft => wipe(0, 1.0 - e(Ease::InOut)),
        Motion::WipeUp => wipe(1, 1.0 - e(Ease::InOut)),
        Motion::WipeDown => wipe(3, 1.0 - e(Ease::InOut)),
    }
}

fn wipe(side: usize, k: f64) -> Pose {
    let mut crop = [0.0; 4];
    crop[side] = k.clamp(0.0, 1.0);
    Pose { crop, ..Pose::REST }
}

/// Pose while going out: `q` goes 0 (still fully in) → 1 (gone). Moves keep
/// their direction: `slide_left` leaves to the left, `wipe_right` hides
/// towards the right.
pub fn exit_pose(m: Motion, q: f64, amount: f64) -> Pose {
    let mut p = enter_pose(m, 1.0 - q, amount);
    p.dx = -p.dx;
    p.dy = -p.dy;
    p.rot = -p.rot;
    if p.crop.iter().any(|c| *c > 0.0) {
        p.crop = [p.crop[2], p.crop[3], p.crop[0], p.crop[1]];
    }
    p
}

/// Pose of a loop at clip time `t`.
pub fn loop_pose(l: Loop, t: f64, period: f64, amount: f64) -> Pose {
    use std::f64::consts::TAU;
    let ph = t / period.max(0.05);
    let a = amount;
    let r = Pose::REST;
    match l {
        Loop::Pulse => Pose {
            scale: 1.0 + 0.06 * a * (0.5 - 0.5 * (TAU * ph).cos()),
            ..r
        },
        Loop::Heartbeat => {
            let f = ph.fract();
            let beat = |c: f64| (-((f - c) / 0.05).powi(2)).exp();
            Pose {
                scale: 1.0 + 0.09 * a * (beat(0.1) + 0.7 * beat(0.3)),
                ..r
            }
        }
        Loop::Float => Pose {
            dy: 0.012 * a * (TAU * ph).sin(),
            ..r
        },
        Loop::Swing => Pose {
            rot: 6.0 * a * (TAU * ph).sin(),
            ..r
        },
        Loop::Wiggle => Pose {
            rot: 3.0 * a * (TAU * 2.0 * ph).sin(),
            dy: 0.004 * a * (TAU * 3.0 * ph).sin(),
            ..r
        },
        Loop::Shake => Pose {
            dx: 0.006 * a * ((TAU * 13.3 * t).sin() + (TAU * 7.1 * t).sin()) / 2.0,
            dy: 0.006 * a * ((TAU * 11.7 * t).sin() + (TAU * 5.3 * t).cos()) / 2.0,
            ..r
        },
        Loop::Flicker => {
            let step = (t * 12.0).floor();
            let n = ((step * 12.9898).sin() * 43_758.545).fract().abs();
            Pose {
                opacity: 1.0 - 0.35 * a * n,
                ..r
            }
        }
        Loop::Spin => Pose {
            rot: 360.0 * ph * a,
            ..r
        },
    }
}

impl Animate {
    pub fn is_empty(&self) -> bool {
        self.enter.is_none() && self.out.is_none() && self.repeat.is_none()
    }

    /// Whether a step blurs, so text needs room around it.
    pub fn blurs(&self) -> bool {
        [&self.enter, &self.out].iter().any(|s| {
            s.as_ref()
                .is_some_and(|s| matches!(s.preset, Motion::Blur | Motion::Whip))
        })
    }

    /// Combined pose at `t` seconds into a clip of length `len`.
    pub fn pose(&self, t: f64, len: f64) -> Pose {
        let mut pose = Pose::REST;
        let cap = |d: f64, other: bool| {
            let d = d.max(0.0);
            if other { d.min(len / 2.0) } else { d.min(len) }
        };
        if let Some(s) = &self.enter {
            let d = cap(s.duration, self.out.is_some());
            if t < d && d > 0.0 {
                pose = pose.then(enter_pose(s.preset, t / d, s.amount));
            }
        }
        if let Some(s) = &self.out {
            let d = cap(s.duration, self.enter.is_some());
            if t > len - d && d > 0.0 {
                pose = pose.then(exit_pose(s.preset, (t - (len - d)) / d, s.amount));
            }
        }
        if let Some(l) = &self.repeat {
            pose = pose.then(loop_pose(l.preset, t, l.period, l.amount));
        }
        pose
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_motion_ends_at_rest() {
        for m in Motion::ALL {
            let p = enter_pose(m, 1.0, 1.0);
            assert!((p.scale - 1.0).abs() < 1e-6, "{m:?} {p:?}");
            assert!(p.dx.abs() < 1e-6 && p.dy.abs() < 1e-6, "{m:?} {p:?}");
            assert!(p.rot.abs() < 1e-6 && p.blur.abs() < 1e-6, "{m:?} {p:?}");
            assert!((p.opacity - 1.0).abs() < 1e-6, "{m:?} {p:?}");
            assert!(p.crop.iter().all(|c| c.abs() < 1e-6), "{m:?} {p:?}");
            assert_eq!(exit_pose(m, 0.0, 1.0).opacity, p.opacity, "{m:?}");
        }
    }

    #[test]
    fn every_motion_starts_away_from_rest() {
        for m in Motion::ALL {
            assert!(!enter_pose(m, 0.0, 1.0).is_rest(), "{m:?}");
        }
    }

    #[test]
    fn slide_left_comes_from_the_right_and_leaves_left() {
        assert!(enter_pose(Motion::SlideLeft, 0.0, 1.0).dx > 0.9);
        assert!(exit_pose(Motion::SlideLeft, 1.0, 1.0).dx < -0.9);
        let w = exit_pose(Motion::WipeRight, 0.5, 1.0);
        assert!(w.crop[0] > 0.0 && w.crop[2] == 0.0);
    }

    #[test]
    fn animate_combines_in_out_loop() {
        let a: Animate = serde_json::from_str(
            r#"{"in":{"preset":"fade","duration":1},"out":{"preset":"zoom_out"},"loop":{"preset":"pulse","period":2}}"#,
        )
        .unwrap();
        assert_eq!(a.out.as_ref().unwrap().duration, 0.5);
        assert!(a.pose(0.0, 4.0).opacity < 0.01);
        assert!((a.pose(2.0, 4.0).opacity - 1.0).abs() < 1e-9);
        assert!(a.pose(1.0, 4.0).scale > 1.05);
        assert!(a.pose(3.99, 4.0).opacity < 0.1);
        // In and out on a clip too short for both share it.
        assert!(a.pose(0.49, 0.6).opacity < 1.0);
        assert!(Animate::default().is_empty());
        assert!(Animate::default().pose(1.0, 2.0).is_rest());
    }

    #[test]
    fn loops_stay_small_and_repeat() {
        for l in Loop::ALL {
            let p = loop_pose(l, 0.37, 1.0, 1.0);
            assert!(p.scale > 0.8 && p.scale < 1.2, "{l:?}");
            assert!(p.dx.abs() < 0.05 && p.dy.abs() < 0.05, "{l:?}");
            if l != Loop::Shake && l != Loop::Flicker && l != Loop::Spin {
                let (a, b) = (loop_pose(l, 0.37, 1.0, 1.0), loop_pose(l, 1.37, 1.0, 1.0));
                let d = (a.scale - b.scale).abs() + (a.rot - b.rot).abs() + (a.dy - b.dy).abs();
                assert!(d < 1e-9, "{l:?}");
            }
        }
    }
}
