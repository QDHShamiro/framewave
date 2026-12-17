//! Pop-in and exit presets for stickers. Every key sits exactly on a frame,
//! so the overshoot peaks and settles on the same frame at any frame rate.

use anyhow::{Result, bail};
use fw_core::{Anim, Ease, Key};

/// How a sticker comes in.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Pop {
    /// Grows to 108 % in 4 frames, settles in 5 more, fades in over 2.
    Clean,
    /// Grows to 118 % in 4 frames and settles in 6, turning in from -12°
    /// and rising 30 px (at 1080p) into place.
    Loud,
    /// No animation.
    None,
}

/// How a sticker leaves.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Exit {
    /// Ends on its last frame.
    Cut,
    /// Swells a little, then shrinks away over 5 frames and is gone on its
    /// last frame.
    Shrink,
}

/// Fast start, soft landing.
const OUT: Ease = Ease::Bezier([0.33, 1.0, 0.68, 1.0]);
/// Soft start and landing.
const IN_OUT: Ease = Ease::Bezier([0.37, 0.0, 0.63, 1.0]);
/// Pulls back a little, then speeds away.
const BACK_IN: Ease = Ease::Bezier([0.36, 0.0, 0.66, -0.56]);

/// Frames the exit takes.
const EXIT_FRAMES: u32 = 5;

/// Transform values of one sticker clip.
#[derive(Debug, Clone, PartialEq)]
pub struct PopKeys {
    pub scale: Anim,
    pub opacity: Anim,
    pub rotation: Anim,
    pub y: Anim,
}

/// A key `n` frames after the clip start.
type FrameKey = (u32, f64, Ease);

/// Fewest frames a clip needs so the pop settles before the exit starts.
pub fn min_frames(pop: Pop, exit: Exit) -> u32 {
    let settle = match pop {
        Pop::Clean => 9,
        Pop::Loud => 10,
        Pop::None => 0,
    };
    match exit {
        Exit::Cut => settle + 1,
        Exit::Shrink => settle + EXIT_FRAMES + 1,
    }
}

/// Keys of a sticker clip `frames` frames long at `fps`, with base scale
/// `scale`, placed `y` px from the centre of a canvas `height` px high.
pub fn pop_keys(
    pop: Pop,
    exit: Exit,
    fps: f64,
    frames: u32,
    (scale, y): (f64, f64),
    height: f64,
) -> Result<PopKeys> {
    let need = min_frames(pop, exit);
    if frames < need {
        bail!(
            "the sticker is {frames} frames long, but this pop and exit need at least {need} frames ({:.2} s at {fps} fps); make it longer, or use pop none or exit cut",
            need as f64 / fps
        );
    }
    let fade: Vec<FrameKey> = vec![(0, 0.0, Ease::Linear), (2, 1.0, Ease::Linear)];
    let (mut grow, fade, turn, rise): (Vec<FrameKey>, _, _, _) = match pop {
        Pop::Clean => {
            let grow = vec![
                (0, 0.0, OUT),
                (4, 1.08 * scale, IN_OUT),
                (9, scale, Ease::Linear),
            ];
            (grow, fade, vec![], vec![])
        }
        Pop::Loud => {
            let grow = vec![
                (0, 0.0, OUT),
                (4, 1.18 * scale, IN_OUT),
                (10, scale, Ease::Linear),
            ];
            let turn = vec![(0, -12.0, OUT), (8, 0.0, Ease::Linear)];
            let rise = vec![(0, y + 30.0 * height / 1080.0, OUT), (6, y, Ease::Linear)];
            (grow, fade, turn, rise)
        }
        Pop::None => (vec![], vec![], vec![], vec![]),
    };
    if exit == Exit::Shrink {
        // Zero on the last frame shown: the clip's end time itself never shows.
        let last = frames - 1;
        let from = last - EXIT_FRAMES;
        if grow.last().is_some_and(|k| k.0 == from) {
            grow.pop();
        }
        grow.extend([(from, scale, BACK_IN), (last, 0.0, Ease::Linear)]);
    }
    let anim = |keys: Vec<FrameKey>, rest: f64| {
        if keys.is_empty() {
            return Anim::Const(rest);
        }
        let key = |(n, v, ease): FrameKey| Key {
            t: n as f64 / fps,
            v,
            ease,
        };
        Anim::Keys(keys.into_iter().map(key).collect())
    };
    Ok(PopKeys {
        scale: anim(grow, scale),
        opacity: anim(fade, 1.0),
        rotation: anim(turn, 0.0),
        y: anim(rise, y),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    const RATES: [f64; 4] = [30.0, 29.97, 30000.0 / 1001.0, 60.0];

    fn at(a: &Anim, fps: f64, frame: u32) -> f64 {
        a.at(frame as f64 / fps)
    }

    fn keys_on_frames(a: &Anim, fps: f64) {
        let Anim::Keys(keys) = a else {
            panic!("not animated: {a:?}")
        };
        assert_eq!(keys[0].t, 0.0, "first key on the start frame");
        for k in keys {
            let n = k.t * fps;
            assert!((n - n.round()).abs() < 1e-9, "key at frame {n} ({fps} fps)");
        }
    }

    #[test]
    fn clean_pop_peaks_on_frame_4_and_settles_on_frame_9() {
        for fps in RATES {
            let k = pop_keys(Pop::Clean, Exit::Cut, fps, 45, (0.5, 40.0), 720.0).unwrap();
            for a in [&k.scale, &k.opacity] {
                keys_on_frames(a, fps);
            }
            assert_eq!(at(&k.scale, fps, 0), 0.0);
            assert_eq!(at(&k.scale, fps, 4), 1.08 * 0.5);
            let pop: Vec<f64> = (0..=9).map(|n| at(&k.scale, fps, n)).collect();
            assert!(pop.windows(2).take(4).all(|w| w[0] < w[1]), "{pop:?}");
            assert!(pop.windows(2).skip(4).all(|w| w[0] > w[1]), "{pop:?}");
            assert!(
                (9..45).all(|n| at(&k.scale, fps, n) == 0.5),
                "settled from frame 9"
            );
            assert_eq!(at(&k.opacity, fps, 0), 0.0);
            assert!(at(&k.opacity, fps, 1) > 0.4 && at(&k.opacity, fps, 1) < 0.6);
            assert_eq!(at(&k.opacity, fps, 2), 1.0);
            assert_eq!(
                (k.rotation.clone(), k.y.clone()),
                (Anim::Const(0.0), Anim::Const(40.0))
            );
        }
    }

    #[test]
    fn loud_pop_overshoots_more_turns_and_rises() {
        for fps in RATES {
            let k = pop_keys(Pop::Loud, Exit::Cut, fps, 30, (2.0, -100.0), 1920.0).unwrap();
            for a in [&k.scale, &k.opacity, &k.rotation, &k.y] {
                keys_on_frames(a, fps);
            }
            assert_eq!(at(&k.scale, fps, 4), 1.18 * 2.0);
            let peak = (0..30).map(|n| at(&k.scale, fps, n)).fold(0.0, f64::max);
            assert_eq!(peak, 1.18 * 2.0, "peak on frame 4");
            assert!(at(&k.scale, fps, 9) > 2.0);
            assert!(
                (10..30).all(|n| at(&k.scale, fps, n) == 2.0),
                "settled from frame 10"
            );
            assert_eq!(
                (at(&k.rotation, fps, 0), at(&k.rotation, fps, 8)),
                (-12.0, 0.0)
            );
            let rise = (at(&k.y, fps, 0), at(&k.y, fps, 3), at(&k.y, fps, 6));
            assert_eq!((rise.0, rise.2), (-100.0 + 30.0 * 1920.0 / 1080.0, -100.0));
            assert!(rise.1 < rise.0 && rise.1 > rise.2);
            assert_eq!(at(&k.opacity, fps, 2), 1.0);
        }
    }

    #[test]
    fn shrink_exit_swells_and_is_gone_on_the_last_frame() {
        for fps in RATES {
            // A 20-frame clip shows frames 0 to 19; its end (frame 20) never shows.
            let k = pop_keys(Pop::Clean, Exit::Shrink, fps, 20, (1.0, 0.0), 1080.0).unwrap();
            keys_on_frames(&k.scale, fps);
            assert_eq!(at(&k.scale, fps, 14), 1.0);
            assert!(at(&k.scale, fps, 16) > 1.0, "swells before it goes");
            assert!(at(&k.scale, fps, 18) < 0.8);
            assert_eq!(at(&k.scale, fps, 19), 0.0, "gone on the last frame shown");
            // The shortest clean pop with a shrink exit settles right as it leaves.
            let k = pop_keys(Pop::Clean, Exit::Shrink, fps, 15, (1.0, 0.0), 1080.0).unwrap();
            let Anim::Keys(keys) = &k.scale else {
                panic!("not animated")
            };
            let frames: Vec<f64> = keys.iter().map(|k| (k.t * fps).round()).collect();
            assert_eq!(frames, [0.0, 4.0, 9.0, 14.0]);
            assert_eq!(keys[2].ease, BACK_IN);
            assert_eq!(at(&k.scale, fps, 14), 0.0);
        }
        let k = pop_keys(Pop::None, Exit::Shrink, 30.0, 6, (0.7, 0.0), 1080.0).unwrap();
        assert_eq!((at(&k.scale, 30.0, 0), at(&k.scale, 30.0, 5)), (0.7, 0.0));
        assert_eq!(k.opacity, Anim::Const(1.0));
        let k = pop_keys(Pop::None, Exit::Cut, 30.0, 1, (0.7, 5.0), 1080.0).unwrap();
        assert_eq!((k.scale, k.y), (Anim::Const(0.7), Anim::Const(5.0)));
    }

    #[test]
    fn too_short_clips_say_how_long_they_must_be() {
        let e = pop_keys(Pop::Loud, Exit::Shrink, 30.0, 15, (1.0, 0.0), 1080.0).unwrap_err();
        let e = e.to_string();
        assert!(
            e.contains("15 frames long") && e.contains("at least 16 frames (0.53 s"),
            "{e}"
        );
        assert_eq!(min_frames(Pop::Clean, Exit::Cut), 10);
        assert_eq!(min_frames(Pop::Clean, Exit::Shrink), 15);
        assert_eq!(min_frames(Pop::None, Exit::Cut), 1);
        assert_eq!(min_frames(Pop::None, Exit::Shrink), 6);
    }
}
