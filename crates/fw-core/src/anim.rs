use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

pub use crate::ease::Ease;

/// A number that is either constant or animated with keyframes.
/// JSON: `1.0` or `[{"t":0,"v":1},{"t":0.25,"v":1.12,"ease":"out"}]`.
/// Key times are seconds relative to the clip start.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(untagged)]
pub enum Anim {
    Const(f64),
    Keys(Vec<Key>),
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct Key {
    pub t: f64,
    pub v: f64,
    /// Easing from this key to the next one.
    #[serde(default, skip_serializing_if = "Ease::is_linear")]
    pub ease: Ease,
}

impl Default for Anim {
    fn default() -> Self {
        Anim::Const(0.0)
    }
}

impl From<f64> for Anim {
    fn from(v: f64) -> Self {
        Anim::Const(v)
    }
}

impl Anim {
    pub fn one() -> Self {
        Anim::Const(1.0)
    }

    pub fn is_const(&self, v: f64) -> bool {
        matches!(self, Anim::Const(c) if *c == v)
    }

    pub fn is_animated(&self) -> bool {
        matches!(self, Anim::Keys(k) if k.len() > 1)
    }

    /// Value at local time `t` (seconds from clip start).
    pub fn at(&self, t: f64) -> f64 {
        match self {
            Anim::Const(v) => *v,
            Anim::Keys(keys) => {
                let Some(first) = keys.first() else {
                    return 0.0;
                };
                if t <= first.t {
                    return first.v;
                }
                for w in keys.windows(2) {
                    let (a, b) = (&w[0], &w[1]);
                    if t < b.t {
                        let span = b.t - a.t;
                        if span <= 0.0 {
                            return b.v;
                        }
                        let k = a.ease.apply((t - a.t) / span);
                        return a.v + (b.v - a.v) * k;
                    }
                }
                keys.last().map(|k| k.v).unwrap_or(0.0)
            }
        }
    }

    /// Integral of the value from 0 to `t`. Used to map timeline time to
    /// source time when `speed` is animated.
    pub fn integral(&self, t: f64) -> f64 {
        if t <= 0.0 {
            return 0.0;
        }
        match self {
            Anim::Const(v) => v * t,
            Anim::Keys(_) => {
                let steps = ((t / 0.002).ceil() as usize).clamp(1, 2_000_000);
                let h = t / steps as f64;
                let mut sum = 0.0;
                let mut prev = self.at(0.0);
                for i in 1..=steps {
                    let cur = self.at(h * i as f64);
                    sum += (prev + cur) * 0.5 * h;
                    prev = cur;
                }
                sum
            }
        }
    }

    /// Shift all key times by `dt` (used when a clip is split). Keys cut off
    /// the front leave a key at 0 with the ease of the segment that was cut,
    /// so a linear, hold or out segment goes on exactly as before.
    pub fn shifted(&self, dt: f64) -> Anim {
        match self {
            Anim::Const(v) => Anim::Const(*v),
            Anim::Keys(keys) => {
                let mut out: Vec<Key> = keys
                    .iter()
                    .map(|k| Key {
                        t: k.t + dt,
                        v: k.v,
                        ease: k.ease,
                    })
                    .collect();
                if dt < 0.0 {
                    let v0 = self.at(-dt);
                    let ease = keys
                        .iter()
                        .rev()
                        .find(|k| k.t <= -dt)
                        .map_or(Ease::Linear, |k| k.ease);
                    out.retain(|k| k.t > 0.0);
                    out.insert(
                        0,
                        Key {
                            t: 0.0,
                            v: v0,
                            ease,
                        },
                    );
                }
                Anim::Keys(out)
            }
        }
    }

    /// Add or replace a key at time `t`, keeping keys sorted.
    pub fn set_key(&mut self, t: f64, v: f64, ease: Ease) {
        let mut keys = match self {
            Anim::Const(c) => vec![Key {
                t: 0.0,
                v: *c,
                ease: Ease::Linear,
            }],
            Anim::Keys(k) => std::mem::take(k),
        };
        if let Some(k) = keys.iter_mut().find(|k| (k.t - t).abs() < 1e-6) {
            k.v = v;
            k.ease = ease;
        } else {
            keys.push(Key { t, v, ease });
            keys.sort_by(|a, b| a.t.total_cmp(&b.t));
        }
        *self = Anim::Keys(keys);
    }

    /// Remove the key at time `t` (within `tol` seconds). Returns false when
    /// there is none. One key left turns the field back into a constant.
    pub fn remove_key(&mut self, t: f64, tol: f64) -> bool {
        let Anim::Keys(keys) = self else {
            return false;
        };
        let Some(i) = keys.iter().position(|k| (k.t - t).abs() <= tol) else {
            return false;
        };
        let gone = keys.remove(i);
        match keys.as_slice() {
            [] => *self = Anim::Const(gone.v),
            [only] => *self = Anim::Const(only.v),
            _ => {}
        }
        true
    }

    /// Key times, sorted (empty for a constant).
    pub fn key_times(&self) -> Vec<f64> {
        match self {
            Anim::Const(_) => vec![],
            Anim::Keys(k) => k.iter().map(|k| k.t).collect(),
        }
    }

    /// Largest value the animation reaches.
    pub fn max_value(&self) -> f64 {
        match self {
            Anim::Const(v) => *v,
            Anim::Keys(keys) => keys.iter().map(|k| k.v).fold(f64::MIN, f64::max),
        }
    }

    /// Smallest value the animation reaches.
    pub fn min_value(&self) -> f64 {
        match self {
            Anim::Const(v) => *v,
            Anim::Keys(keys) => keys.iter().map(|k| k.v).fold(f64::MAX, f64::min),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn const_and_linear() {
        assert_eq!(Anim::Const(2.0).at(5.0), 2.0);
        let a = Anim::Keys(vec![
            Key {
                t: 0.0,
                v: 0.0,
                ease: Ease::Linear,
            },
            Key {
                t: 2.0,
                v: 10.0,
                ease: Ease::Linear,
            },
        ]);
        assert!((a.at(1.0) - 5.0).abs() < 1e-9);
        assert_eq!(a.at(-1.0), 0.0);
        assert_eq!(a.at(3.0), 10.0);
    }

    #[test]
    fn integral_matches_area() {
        let a = Anim::Keys(vec![
            Key {
                t: 0.0,
                v: 1.0,
                ease: Ease::Linear,
            },
            Key {
                t: 2.0,
                v: 3.0,
                ease: Ease::Linear,
            },
        ]);
        assert!((a.integral(2.0) - 4.0).abs() < 1e-6);
        assert!((Anim::Const(2.0).integral(1.5) - 3.0).abs() < 1e-12);
    }

    #[test]
    fn json_forms() {
        let a: Anim = serde_json::from_str("1.5").unwrap();
        assert_eq!(a, Anim::Const(1.5));
        let b: Anim =
            serde_json::from_str(r#"[{"t":0,"v":1},{"t":1,"v":2,"ease":"out"}]"#).unwrap();
        assert!(b.is_animated());
    }

    #[test]
    fn shift_keeps_value_at_cut() {
        let a = Anim::Keys(vec![
            Key {
                t: 0.0,
                v: 0.0,
                ease: Ease::Linear,
            },
            Key {
                t: 4.0,
                v: 4.0,
                ease: Ease::Linear,
            },
        ]);
        let s = a.shifted(-1.0);
        assert!((s.at(0.0) - 1.0).abs() < 1e-9);
        assert!((s.at(3.0) - 4.0).abs() < 1e-9);
    }

    #[test]
    fn shift_keeps_the_ease_of_the_cut_segment() {
        for ease in [Ease::Linear, Ease::Hold, Ease::Out] {
            let key = |t, v| Key { t, v, ease };
            let a = Anim::Keys(vec![key(0.0, 0.5), key(1.0, 0.8), key(1.3, 0.5)]);
            for cut in [1.0, 1.1] {
                let s = a.shifted(-cut);
                // Off the key times, where a hold jumps.
                for i in 0..50 {
                    let t = f64::from(i) / 100.0 + 0.005;
                    let (got, want) = (s.at(t), a.at(t + cut));
                    assert!((got - want).abs() < 1e-9, "{ease:?} cut {cut} at {t}");
                }
            }
        }
    }

    #[test]
    fn eases_hit_endpoints() {
        for e in [
            Ease::Linear,
            Ease::In,
            Ease::Out,
            Ease::InOut,
            Ease::Back,
            Ease::Expo,
            Ease::Bounce,
            Ease::Elastic,
            Ease::Sine,
            Ease::Circ,
        ] {
            assert!(e.apply(0.0).abs() < 1e-3, "{e:?}");
            assert!((e.apply(1.0) - 1.0).abs() < 1e-3, "{e:?}");
        }
    }

    #[test]
    fn bounce_and_elastic_overshoot_or_rebound() {
        // Bounce touches the end value early, then bounces off it.
        assert!((Ease::Bounce.apply(1.0 / 2.75) - 1.0).abs() < 1e-9);
        assert!(Ease::Bounce.apply(0.5) < 1.0);
        // Elastic goes past the end value before it settles.
        assert!((0.0..1.0).any_over(|x| Ease::Elastic.apply(x) > 1.0));
        assert!((Ease::Sine.apply(0.5) - 0.5).abs() < 1e-9);
    }

    #[test]
    fn remove_key_back_to_const() {
        let mut a = Anim::Const(1.0);
        a.set_key(0.0, 1.0, Ease::Linear);
        a.set_key(2.0, 3.0, Ease::Out);
        a.set_key(4.0, 5.0, Ease::Linear);
        assert_eq!(a.key_times(), vec![0.0, 2.0, 4.0]);
        assert!(a.remove_key(2.001, 0.01));
        assert!(!a.remove_key(3.0, 0.01));
        assert!((a.at(2.0) - 3.0).abs() < 1e-9);
        assert!(a.remove_key(4.0, 0.01));
        assert_eq!(a, Anim::Const(1.0));
        assert!(!a.remove_key(0.0, 0.01));
    }

    trait AnyOver {
        fn any_over(self, f: impl Fn(f64) -> bool) -> bool;
    }
    impl AnyOver for std::ops::Range<f64> {
        fn any_over(self, f: impl Fn(f64) -> bool) -> bool {
            (0..1000).any(|i| f(self.start + (self.end - self.start) * i as f64 / 1000.0))
        }
    }
}
