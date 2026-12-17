//! Per-letter and per-word text animation: typewriter, word by word,
//! karaoke. Pure functions of time, like `motion`.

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
}

impl TextMotion {
    pub const ALL: [TextMotion; 6] = [
        TextMotion::Typewriter,
        TextMotion::Words,
        TextMotion::Pop,
        TextMotion::Rise,
        TextMotion::Karaoke,
        TextMotion::Highlight,
    ];
}

fn yellow() -> Option<String> {
    Some("#ffd400".into())
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct TextAnim {
    pub style: TextMotion,
    /// Seconds per letter (typewriter) or word. 0 = spread over the first
    /// 70% of the clip.
    #[serde(default, skip_serializing_if = "is_zero")]
    pub per: f64,
    /// Start time of each word in seconds from the clip start (from the
    /// transcript). Wins over `per`.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub times: Vec<f64>,
    /// Colour of the spoken word (karaoke, highlight).
    #[serde(default = "yellow", skip_serializing_if = "Option::is_none")]
    pub highlight: Option<String>,
}

fn is_zero(v: &f64) -> bool {
    *v == 0.0
}

/// How one letter looks: `scale` around its own centre, `dy` in em.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct GlyphLook {
    pub alpha: f32,
    pub scale: f32,
    pub dy: f32,
    pub lit: bool,
}

impl GlyphLook {
    pub const PLAIN: GlyphLook = GlyphLook {
        alpha: 1.0,
        scale: 1.0,
        dy: 0.0,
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
        }
        g
    }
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
}
