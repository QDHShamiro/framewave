//! Per-letter and per-word text animation: typewriter, word by word,
//! karaoke, blur-in, glitch and more. Pure functions of time, like
//! `motion`.

use std::f64::consts::TAU;

use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

use crate::anim::Ease;

/// Per-letter / per-word text animation.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum TextMotion {
    /// Letters appear one by one.
    Typewriter,
    /// Words fade in one by one.
    Words,
    /// Words pop in one by one.
    Pop,
    /// Words rise in one by one.
    Rise,
    /// All words show; the spoken word lights up and grows.
    Karaoke,
    /// All words show; spoken words stay coloured.
    Highlight,
    /// Letters come into focus one by one: blurred, see-through and a bit
    /// big, then sharp.
    BlurIn,
    /// Words slide up into place one by one, cut off below their line.
    Reveal,
    /// Letters bob up and down in a wave for the whole clip.
    Wave,
    /// Letters jitter in with an RGB split and flicker, then settle.
    Glitch,
    /// Letters drop in one by one and bounce to rest.
    Bounce,
}

impl TextMotion {
    pub const ALL: [TextMotion; 11] = [
        TextMotion::Typewriter,
        TextMotion::Words,
        TextMotion::Pop,
        TextMotion::Rise,
        TextMotion::Karaoke,
        TextMotion::Highlight,
        TextMotion::BlurIn,
        TextMotion::Reveal,
        TextMotion::Wave,
        TextMotion::Glitch,
        TextMotion::Bounce,
    ];

    /// How far letters reach out of their place while animating (moves,
    /// growth and blur), in em, so the renderer can leave room.
    pub fn reach(self) -> f32 {
        match self {
            TextMotion::BlurIn => 0.7,
            TextMotion::Bounce => 1.0,
            _ => 0.4,
        }
    }
}

/// Steps per wave cycle. Letters stay within 0.004 em of the smooth wave,
/// and its looks repeat every cycle, so the renderer can reuse its images
/// instead of drawing the text again every frame.
const WAVE_STEPS: f64 = 96.0;

fn yellow() -> Option<String> {
    Some("#ffd400".into())
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct TextAnim {
    pub style: TextMotion,
    /// Seconds per letter (typewriter, blur_in, glitch, bounce) or word.
    /// 0 = spread over the first 70% of the clip.
    #[serde(default, skip_serializing_if = "is_zero")]
    pub per: f64,
    /// Start time of each word in seconds from the clip start (from the
    /// transcript). Wins over `per`; letter motions then go word by word.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub times: Vec<f64>,
    /// Colour of the spoken word (karaoke, highlight).
    #[serde(default = "yellow", skip_serializing_if = "Option::is_none")]
    pub highlight: Option<String>,
}

fn is_zero(v: &f64) -> bool {
    *v == 0.0
}

/// How one letter looks: `scale` around its own centre; `dx`, `dy`, the
/// `blur` radius and the RGB `split` in em; `mask` cuts the letter off at
/// its line box.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct GlyphLook {
    pub alpha: f32,
    pub scale: f32,
    pub dx: f32,
    pub dy: f32,
    pub blur: f32,
    pub split: f32,
    pub mask: bool,
    pub lit: bool,
}

impl GlyphLook {
    pub const PLAIN: GlyphLook = GlyphLook {
        alpha: 1.0,
        scale: 1.0,
        dx: 0.0,
        dy: 0.0,
        blur: 0.0,
        split: 0.0,
        mask: false,
        lit: false,
    };
}

impl TextAnim {
    fn unit_start(&self, i: usize, n: usize, len: f64) -> f64 {
        if let Some(t) = self.times.get(i) {
            return *t;
        }
        let per = if self.per > 0.0 {
            self.per
        } else {
            len * 0.7 / n.max(1) as f64
        };
        i as f64 * per
    }

    /// Start of a letter for letter motions: letter after letter, or word
    /// after word when `times` comes from speech.
    fn letter_start(&self, letter: (usize, usize), word: (usize, usize), len: f64) -> f64 {
        let (i, n) = if self.times.is_empty() { letter } else { word };
        self.unit_start(i, n, len)
    }

    /// Look of letter `ch` (of `chars`, spaces not counted) in word `word`
    /// (of `words`) at `t` seconds into a clip of length `len`.
    pub fn look(
        &self,
        t: f64,
        len: f64,
        (ch, chars): (usize, usize),
        (word, words): (usize, usize),
    ) -> GlyphLook {
        let mut g = GlyphLook::PLAIN;
        let since = |start: f64, dur: f64| ((t - start) / dur).clamp(0.0, 1.0);
        let letter = || self.letter_start((ch, chars), (word, words), len);
        match self.style {
            TextMotion::Typewriter => {
                let s = self.unit_start(ch, chars, len);
                g.alpha = if t >= s { 1.0 } else { 0.0 };
            }
            TextMotion::Words => {
                let q = since(self.unit_start(word, words, len), 0.18);
                g.alpha = q as f32;
            }
            TextMotion::Pop => {
                let q = since(self.unit_start(word, words, len), 0.16);
                g.alpha = (q * 4.0).min(1.0) as f32;
                g.scale = (0.4 + 0.6 * Ease::Back.apply(q)) as f32;
            }
            TextMotion::Rise => {
                let q = since(self.unit_start(word, words, len), 0.25);
                g.alpha = Ease::Sine.apply(q) as f32;
                g.dy = (0.35 * (1.0 - Ease::Out.apply(q))) as f32;
            }
            TextMotion::Karaoke => {
                let s = self.unit_start(word, words, len);
                let next = if word + 1 < words {
                    self.unit_start(word + 1, words, len)
                } else {
                    len
                };
                if t >= s && t < next {
                    g.lit = true;
                    let q = since(s, 0.1);
                    g.scale = (1.0 + 0.12 * Ease::Back.apply(q)) as f32;
                }
            }
            TextMotion::Highlight => {
                g.lit = t >= self.unit_start(word, words, len);
            }
            TextMotion::BlurIn => blur_in(&mut g, t - letter()),
            TextMotion::Reveal => reveal(&mut g, t - self.unit_start(word, words, len)),
            TextMotion::Wave => {
                let step = (1.1 * t * WAVE_STEPS).round().rem_euclid(WAVE_STEPS);
                let phase = step / WAVE_STEPS - 0.09 * ch as f64;
                g.dy = (0.12 * (TAU * phase).sin()) as f32;
            }
            TextMotion::Glitch => glitch(&mut g, t - letter(), ch),
            TextMotion::Bounce => bounce(&mut g, t - letter()),
        }
        g
    }
}

/// Blurred, see-through and 15% big to sharp in 0.35 s, `since` seconds
/// after the letter starts.
fn blur_in(g: &mut GlyphLook, since: f64) {
    let k = 1.0 - Ease::Out.apply(since / 0.35);
    g.alpha = (1.0 - k) as f32;
    g.scale = (1.0 + 0.15 * k) as f32;
    g.blur = (0.35 * k) as f32;
}

/// Slides up from 1.2 em below into place in 0.5 s (expo out: fast, then a
/// soft landing), cut off at its line box. Hidden before it starts.
fn reveal(g: &mut GlyphLook, since: f64) {
    let q = (since / 0.5).clamp(0.0, 1.0);
    if q < 1.0 {
        g.dy = (1.2 * 2f64.powf(-10.0 * q)) as f32;
        g.mask = true;
        g.alpha = if since < 0.0 { 0.0 } else { 1.0 };
    }
}

/// Drops from 0.9 em above and bounces to rest in 0.6 s.
fn bounce(g: &mut GlyphLook, since: f64) {
    let q = (since / 0.6).clamp(0.0, 1.0);
    if q < 1.0 {
        g.alpha = (q * 4.0).min(1.0) as f32;
        g.dy = (-0.9 * (1.0 - Ease::Bounce.apply(q))) as f32;
    }
}

/// Glitch for letter `i`, `since` seconds after it starts: it jumps
/// sideways, splits its colours and flickers, calmer each moment, and is
/// plain from 0.35 s on. Hidden before it starts.
fn glitch(g: &mut GlyphLook, since: f64, i: usize) {
    if since < 0.0 {
        g.alpha = 0.0;
        return;
    }
    let q = since / 0.35;
    if q >= 1.0 {
        return;
    }
    // New noise 24 times a second, the same on every render.
    let h = hash(i as u32, (since * 24.0) as u32);
    let noise = |k: u32| ((h >> (8 * k)) & 0xff) as f32 / 255.0 - 0.5;
    let calm = (1.0 - q) as f32;
    g.dx = noise(0) * 0.35 * calm;
    g.split = noise(1) * 0.16 * calm;
    if noise(2) < -0.2 {
        g.alpha = 0.3;
    }
}

/// Small integer hash for repeatable noise without a random generator.
fn hash(a: u32, b: u32) -> u32 {
    let mut x = a.wrapping_mul(0x9e37_79b9) ^ b.wrapping_mul(0x85eb_ca6b) ^ 0x27d4_eb2f;
    x ^= x >> 16;
    x = x.wrapping_mul(0x7feb_352d);
    x ^= x >> 15;
    x = x.wrapping_mul(0x846c_a68b);
    x ^ (x >> 16)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn words_appear_in_order() {
        let a = TextAnim {
            style: TextMotion::Pop,
            per: 0.5,
            times: vec![],
            highlight: yellow(),
        };
        let at = |t, w| a.look(t, 3.0, (0, 10), (w, 3)).alpha;
        assert_eq!(at(0.6, 0), 1.0);
        assert!(at(0.6, 1) > 0.0);
        assert_eq!(at(0.6, 2), 0.0);
        assert_eq!(at(2.0, 2), 1.0);
    }

    #[test]
    fn karaoke_lights_the_spoken_word() {
        let a = TextAnim {
            style: TextMotion::Karaoke,
            per: 0.0,
            times: vec![0.0, 0.4, 1.1],
            highlight: yellow(),
        };
        let lit = |t| {
            (0..3)
                .map(|w| a.look(t, 2.0, (0, 9), (w, 3)).lit)
                .collect::<Vec<_>>()
        };
        assert_eq!(lit(0.2), [true, false, false]);
        assert_eq!(lit(0.5), [false, true, false]);
        assert_eq!(lit(1.5), [false, false, true]);
    }

    #[test]
    fn typewriter_spreads_over_the_clip() {
        let a = TextAnim {
            style: TextMotion::Typewriter,
            per: 0.0,
            times: vec![],
            highlight: None,
        };
        assert_eq!(a.look(0.0, 1.0, (0, 10), (0, 2)).alpha, 1.0);
        assert_eq!(a.look(0.3, 1.0, (9, 10), (1, 2)).alpha, 0.0);
        assert_eq!(a.look(0.7, 1.0, (9, 10), (1, 2)).alpha, 1.0);
    }

    /// `style` with 0.1 s per letter or word.
    fn every_tenth(style: TextMotion) -> TextAnim {
        TextAnim {
            style,
            per: 0.1,
            times: vec![],
            highlight: None,
        }
    }

    #[test]
    fn blur_in_starts_blurred_and_ends_plain() {
        let a = every_tenth(TextMotion::BlurIn);
        // Letter 3 starts at 0.3 s.
        let at = |t| a.look(t, 2.0, (3, 10), (0, 2));
        let start = at(0.1);
        assert!(start.blur > 0.3 && start.scale > 1.1);
        assert_eq!(start.alpha, 0.0);
        let mid = at(0.4);
        assert!(mid.blur > 0.0 && mid.blur < start.blur);
        assert!(mid.alpha > 0.0 && mid.alpha < 1.0);
        assert_eq!(at(1.0), GlyphLook::PLAIN);
    }

    #[test]
    fn reveal_is_masked_and_ends_plain() {
        let a = every_tenth(TextMotion::Reveal);
        // Word 1 starts at 0.1 s.
        let at = |t| a.look(t, 2.0, (4, 8), (1, 2));
        let before = at(0.05);
        assert!(before.mask);
        assert_eq!(before.alpha, 0.0);
        let during = at(0.2);
        assert!(during.mask && during.alpha == 1.0);
        assert!(during.dy > 0.0 && during.dy < 1.2, "{}", during.dy);
        assert_eq!(at(0.7), GlyphLook::PLAIN);
    }

    #[test]
    fn wave_is_periodic_and_visible_from_the_start() {
        let a = every_tenth(TextMotion::Wave);
        let at = |t, i| a.look(t, 4.0, (i, 6), (0, 1));
        assert!((0..6).all(|i| at(0.0, i).alpha == 1.0));
        let period = 1.0 / 1.1;
        for i in 0..6 {
            assert!((at(0.3, i).dy - at(0.3 + period, i).dy).abs() < 1e-5);
            assert!((at(0.3, i).dy - at(0.3 + 3.0 * period, i).dy).abs() < 1e-5);
        }
        assert_ne!(at(0.3, 0).dy, at(0.3, 3).dy, "letters move out of step");
        let top = (0..40)
            .map(|k| at(k as f64 * 0.025, 2).dy)
            .fold(0.0, f32::max);
        assert!(top > 0.11 && top <= 0.12, "{top}");
    }

    #[test]
    fn wave_repeats_a_few_looks_exactly() {
        let a = every_tenth(TextMotion::Wave);
        let looks = |t: f64| {
            (0..6)
                .map(|i| a.look(t, 30.0, (i, 6), (0, 1)))
                .collect::<Vec<_>>()
        };
        assert_eq!(looks(0.3), looks(0.3 + 2.0 / 1.1), "two cycles later");
        // 20 s at 30 fps: a smooth wave would show 300 different frames.
        let mut seen: Vec<Vec<GlyphLook>> = Vec::new();
        for f in 0..600 {
            let l = looks(f as f64 / 30.0);
            if !seen.contains(&l) {
                seen.push(l);
            }
        }
        assert!(seen.len() <= 96, "{} different frames", seen.len());
    }

    #[test]
    fn glitch_is_repeatable_and_ends_plain() {
        let a = every_tenth(TextMotion::Glitch);
        // Letter 2 starts at 0.2 s.
        let at = |t| a.look(t, 2.0, (2, 5), (0, 1));
        assert_eq!(at(0.1).alpha, 0.0, "not in yet");
        let run = || {
            (0..9)
                .map(|k| at(0.2 + k as f64 * 0.04))
                .collect::<Vec<_>>()
        };
        let first = run();
        assert_eq!(first, run(), "same time, same noise");
        assert!(first.iter().any(|g| g.dx != 0.0) && first.iter().any(|g| g.split != 0.0));
        assert!(
            first.windows(2).any(|w| w[0].dx != w[1].dx),
            "jumps over time"
        );
        // Letter 3 starts 0.1 s later: same moment of its glitch, own noise.
        assert_ne!(at(0.25), a.look(0.35, 2.0, (3, 5), (0, 1)));
        assert_eq!(at(0.6), GlyphLook::PLAIN);
    }

    #[test]
    fn bounce_lands_and_ends_at_rest() {
        let a = every_tenth(TextMotion::Bounce);
        // Letter 1 starts at 0.1 s.
        let at = |t| a.look(t, 2.0, (1, 4), (0, 1));
        assert_eq!(at(0.0).alpha, 0.0);
        assert!(at(0.12).dy < -0.8, "starts above its place");
        let dys: Vec<f32> = (0..60).map(|k| at(0.1 + k as f64 * 0.01).dy).collect();
        assert!(dys.iter().any(|d| d.abs() < 0.01), "touches down");
        assert!(dys[30..].iter().any(|d| *d < -0.01), "bounces back up");
        assert_eq!(at(0.75), GlyphLook::PLAIN);
    }

    #[test]
    fn letter_motions_follow_word_times_from_speech() {
        let a = TextAnim {
            times: vec![0.0, 1.0],
            ..every_tenth(TextMotion::BlurIn)
        };
        // Letter 4 is in word 1, spoken at 1 s.
        assert_eq!(a.look(0.9, 3.0, (4, 8), (1, 2)).alpha, 0.0);
        assert_eq!(a.look(1.5, 3.0, (4, 8), (1, 2)), GlyphLook::PLAIN);
        assert_eq!(a.look(0.5, 3.0, (3, 8), (0, 2)), GlyphLook::PLAIN);
    }
}
