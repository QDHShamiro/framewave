//! Camera moves on a clip's transform: zoom punches, optionally into a
//! point, and shake hits. Both keep the keys the clip already has.

use std::collections::BTreeMap;

use anyhow::{Result, bail};
use fw_core::{Anim, Clip, Ease, Key, Op, Project};

/// Seconds a punch takes to zoom in fully.
const PUNCH_RISE: f64 = 0.02;
/// Seconds a shake hit takes to reach full strength.
const SHAKE_RISE: f64 = 0.01;
/// Most the keys may stray from the curve they stand for: 0.1 px of zoom
/// at the edge of a 1920 px frame, 0.2 px of shake.
const TOLERANCE: f64 = 1e-4;
/// Shortest span that straight keys still split in half.
const MIN_GAP: f64 = 0.002;

/// One hit: rises in a straight line from `start` to its peak at `at`,
/// then eases out back to rest at `end`. Clip-local seconds.
#[derive(Debug, Clone, Copy)]
struct Hit {
    start: f64,
    at: f64,
    end: f64,
}

impl Hit {
    fn new(at: f64, rise: f64, len: f64) -> Hit {
        let at = crate::round(at);
        Hit {
            start: crate::round(at - rise),
            at,
            end: crate::round(at + len),
        }
    }

    /// 0 at rest, 1 at the peak.
    fn lift(&self, t: f64) -> f64 {
        if t <= self.start || t >= self.end {
            0.0
        } else if t < self.at {
            (t - self.start) / (self.at - self.start)
        } else {
            1.0 - Ease::Out.apply((t - self.at) / (self.end - self.at))
        }
    }
}

/// Hits at the clip-local times that fall inside a clip of `duration`.
fn hits(at: &[f64], rise: f64, len: f64, duration: f64) -> Vec<Hit> {
    let mut hits: Vec<Hit> = at
        .iter()
        .filter(|t| (0.0..=duration).contains(*t))
        .map(|&t| Hit::new(t, rise, len))
        .collect();
    hits.sort_by(|a, b| a.at.total_cmp(&b.at));
    hits.dedup_by(|b, a| a.at == b.at);
    hits
}

/// Groups timeline `times` by the clip that shows there (top-most visible
/// video track), as clip-local times.
pub(crate) fn by_clip<'a>(p: &'a Project, times: &[f64]) -> Vec<(&'a Clip, Vec<f64>)> {
    let mut per: BTreeMap<&str, (&Clip, Vec<f64>)> = BTreeMap::new();
    for &t in times {
        if let Some(c) = crate::social::clip_at(p, t) {
            per.entry(&c.id)
                .or_insert((c, Vec::new()))
                .1
                .push(t - c.start);
        }
    }
    per.into_values().collect()
}

/// Zoom punch on clip `c` at clip-local times `at`: the zoom jumps to
/// `1 + amount` times the clip's own scale and eases back over `len`
/// seconds. With a `point` (x, y from 0 to 1 across the picture) it zooms
/// into that point: the anchor moves there as each punch starts and back
/// when it ends, while the clip is at scale 1, so the picture never jumps.
pub fn punch(
    c: &Clip,
    at: &[f64],
    amount: f64,
    len: f64,
    point: Option<(f64, f64)>,
) -> Result<Vec<Op>> {
    let hits = hits(at, PUNCH_RISE, len, c.duration);
    let scale = with_hits(
        &c.transform.scale,
        &hits,
        c.duration,
        (1.0, 1.0 + amount),
        |a, b| a * b,
    );
    let mut ops = vec![set(c, "transform.scale", &scale)];
    let Some((x, y)) = point else {
        return Ok(ops);
    };
    let spans = hits.iter().map(|h| (h.start.max(0.0), h.end)).collect();
    let windows = crate::merge_ranges(spans, 0.0);
    for t in windows.iter().flat_map(|&(a, b)| [a, b]) {
        if t > 0.0 && t < c.duration {
            at_rest(c, t)?;
        }
    }
    let tr = &c.transform;
    for (path, old, v) in [
        ("transform.anchor_x", &tr.anchor_x, x),
        ("transform.anchor_y", &tr.anchor_y, y),
    ] {
        let anchor = hold_anchor(c, path, old, &windows, v)?;
        ops.push(set(c, path, &anchor));
    }
    Ok(ops)
}

/// Shake hits on clip `c` at clip-local times `at`: the shake jumps to
/// `peak` (a fraction of the canvas width; 0.015 is a clean hit) and eases
/// out to still over `len` seconds. Where the clip already shakes harder,
/// that stays.
pub fn shake(c: &Clip, at: &[f64], peak: f64, len: f64) -> Op {
    let hits = hits(at, SHAKE_RISE, len, c.duration);
    let shake = with_hits(&c.transform.shake, &hits, c.duration, (0.0, peak), f64::max);
    set(c, "transform.shake", &shake)
}

/// `base` with `hits` laid over it as `merge(old value, hit value)`; a hit
/// goes from `rest` to `peak` and back. Keys go at every hit edge and old
/// key with the hit's or the old key's ease, or `in` or `out` where a hit
/// cuts an old ease into a piece of that shape. Where no ease follows the
/// curve (a hit on a value that moves), straight keys follow it closely.
fn with_hits(
    base: &Anim,
    hits: &[Hit],
    duration: f64,
    (rest, peak): (f64, f64),
    merge: impl Fn(f64, f64) -> f64,
) -> Anim {
    let mut times = vec![0.0];
    for h in hits {
        times.extend([h.start.max(0.0), h.at, h.end.min(duration)]);
    }
    times.extend(base.key_times());
    times.sort_by(f64::total_cmp);
    times.dedup_by(|b, a| (*b - *a).abs() < 1e-6);
    let value = |t: f64| {
        let lift = hits.iter().map(|h| h.lift(t)).fold(0.0, f64::max);
        merge(base.at(t), rest + (peak - rest) * lift)
    };
    let mut keys = Vec::new();
    for w in times.windows(2) {
        let (a, b) = (w[0], w[1]);
        let eases = [ease_between(hits, base, a, b), Ease::In, Ease::Out];
        match eases.into_iter().find(|&e| follows(&value, a, b, e)) {
            Some(ease) => keys.push(key(a, value(a), ease)),
            None => straight(&value, a, b, &mut keys),
        }
    }
    if let Some(&last) = times.last() {
        keys.push(key(last, value(last), base_ease(base, last)));
    }
    Anim::Keys(keys)
}

/// True when easing from `a` to `b` with `ease` stays within TOLERANCE of
/// `value` all the way.
fn follows(value: &impl Fn(f64) -> f64, a: f64, b: f64, ease: Ease) -> bool {
    let (va, vb) = (value(a), value(b));
    (1..32).all(|i| {
        let x = f64::from(i) / 32.0;
        let keyed = va + (vb - va) * ease.apply(x);
        (keyed - value(a + (b - a) * x)).abs() <= TOLERANCE
    })
}

/// Straight keys from `a` up to `b` that follow `value`: a span with a
/// corner (where one hit takes over from another) splits there, any other
/// span in half, until a straight line follows.
fn straight(value: &impl Fn(f64) -> f64, a: f64, b: f64, keys: &mut Vec<Key>) {
    let line = |a, b| follows(value, a, b, Ease::Linear);
    if b - a < 2.0 * MIN_GAP || line(a, b) {
        keys.push(key(a, value(a), Ease::Linear));
        return;
    }
    let mid = corner(value, a, b)
        .filter(|&t| line(a, t) && line(t, b))
        .unwrap_or(((a + b) / 2.0 * 1e6).round() / 1e6);
    straight(value, a, mid, keys);
    straight(value, mid, b, keys);
}

/// Where the line `value` leaves `a` on meets the line it reaches `b` on,
/// if that is inside the span.
fn corner(value: &impl Fn(f64) -> f64, a: f64, b: f64) -> Option<f64> {
    let d = (b - a) / 64.0;
    let leave = (value(a + d) - value(a)) / d;
    let reach = (value(b) - value(b - d)) / d;
    let t = (value(b) - value(a) + leave * a - reach * b) / (leave - reach);
    let t = (t * 1e6).round() / 1e6;
    (t > a && t < b).then_some(t)
}

fn key(t: f64, v: f64, ease: Ease) -> Key {
    Key {
        t,
        v: (v * 1e6).round() / 1e6,
        ease,
    }
}

/// Ease from key time `a` to `b`: the strongest hit's shape there
/// (straight up, eased down), else the old animation's own ease.
fn ease_between(hits: &[Hit], base: &Anim, a: f64, b: f64) -> Ease {
    let m = (a + b) / 2.0;
    let top = hits.iter().max_by(|x, y| x.lift(m).total_cmp(&y.lift(m)));
    match top {
        Some(h) if h.lift(m) > 0.0 && m < h.at => Ease::Linear,
        Some(h) if h.lift(m) > 0.0 => Ease::Out,
        _ => base_ease(base, a),
    }
}

/// Ease the old animation uses from time `t` on.
fn base_ease(base: &Anim, t: f64) -> Ease {
    match base {
        Anim::Keys(keys) => keys
            .iter()
            .rev()
            .find(|k| k.t <= t + 1e-9)
            .map_or(Ease::Linear, |k| k.ease),
        Anim::Const(_) => Ease::Linear,
    }
}

/// Errors unless `c` is at scale 1 and unturned at clip-local time `t`,
/// the only moments where moving its anchor can't be seen.
fn at_rest(c: &Clip, t: f64) -> Result<()> {
    let pose = c.animate.pose(t, c.duration);
    let scale = c.transform.scale.at(t) * pose.scale;
    let turn = c.transform.rotation.at(t) + pose.rot;
    if (scale - 1.0).abs() > 1e-9 || turn.abs() > 1e-9 {
        bail!(
            "clip {} is at scale {scale:.3} and rotation {turn:.1} at {:.3} s, where a punch \
             into a point must move its anchor; that only works while the clip is at scale 1 \
             and rotation 0, else the picture jumps. Punch without a point at that time, or \
             set transform.anchor_x and transform.anchor_y for the whole clip and punch \
             without a point",
            c.id,
            c.start + t
        );
    }
    Ok(())
}

/// Anchor that sits on `v` through every window and keeps `old` outside
/// them. Every key holds, so the anchor only changes at a window edge.
fn hold_anchor(c: &Clip, path: &str, old: &Anim, windows: &[(f64, f64)], v: f64) -> Result<Anim> {
    if let Anim::Keys(keys) = old
        && keys
            .windows(2)
            .any(|w| w[0].ease != Ease::Hold && w[0].v != w[1].v)
    {
        bail!(
            "clip {} glides {path} from key to key; a punch into a point needs every {path} \
             key to use ease hold, so punch without a point or set those keys to ease hold",
            c.id
        );
    }
    let inside = |t: f64| windows.iter().any(|&(a, b)| t >= a && t < b);
    let mut times = vec![0.0];
    let edges = windows.iter().flat_map(|&(a, b)| [a, b]);
    times.extend(edges.filter(|&t| t < c.duration));
    times.extend(old.key_times());
    times.sort_by(f64::total_cmp);
    times.dedup_by(|b, a| (*b - *a).abs() < 1e-6);
    let keys = times
        .into_iter()
        .map(|t| Key {
            t,
            v: if inside(t) { v } else { old.at(t) },
            ease: Ease::Hold,
        })
        .collect();
    Ok(Anim::Keys(keys))
}

fn set(c: &Clip, path: &str, a: &Anim) -> Op {
    Op::Set {
        clip: c.id.clone(),
        path: path.into(),
        value: serde_json::to_value(a).unwrap_or_default(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use fw_core::Editor;

    fn clip(scale: Anim) -> Clip {
        let mut c = Clip::media("a.mp4", 10.0, 4.0);
        c.id = "c1".into();
        c.transform.scale = scale;
        c
    }

    /// The clip after `ops`, applied the way the editor does.
    fn after(c: &Clip, ops: &[Op]) -> Clip {
        let mut ed = Editor::new(Project::with_size(1920, 1080, 30.0));
        ed.edit(&[Op::AddClip {
            track: "v1".into(),
            clip: c.clone(),
        }])
        .unwrap();
        ed.edit(ops).unwrap();
        ed.project().clip("c1").unwrap().clone()
    }

    fn near(a: f64, b: f64) -> bool {
        (a - b).abs() < 1e-6
    }

    fn keys(k: &[(f64, f64, Ease)]) -> Anim {
        Anim::Keys(k.iter().map(|&(t, v, ease)| Key { t, v, ease }).collect())
    }

    /// Largest gap over the clip's 4 s between `got` and `want`.
    fn worst(got: &Anim, want: impl Fn(f64) -> f64) -> (f64, f64) {
        (0..=4000)
            .map(|i| f64::from(i) / 1000.0)
            .map(|t| ((got.at(t) - want(t)).abs(), t))
            .fold((0.0, 0.0), |a, b| if b.0 > a.0 { b } else { a })
    }

    #[test]
    fn punch_multiplies_into_a_push_in() {
        let hit = Hit::new(1.0, PUNCH_RISE, 0.3);
        let mut bases: Vec<Anim> = [
            Ease::Linear,
            Ease::In,
            Ease::Out,
            Ease::InOut,
            Ease::EasyEase,
            Ease::Sine,
            Ease::Back,
            Ease::Hold,
        ]
        .map(|e| keys(&[(0.0, 1.0, e), (2.0, 1.2, Ease::Linear)]))
        .into();
        // Old keys inside the punch: a flat one and a push-in's end.
        bases.push(keys(&[(0.0, 1.0, Ease::Linear), (1.1, 1.0, Ease::Linear)]));
        bases.push(keys(&[(0.0, 1.0, Ease::Out), (1.15, 1.2, Ease::InOut)]));
        for base in bases {
            let c = clip(base.clone());
            let out = after(&c, &punch(&c, &[1.0], 0.1, 0.3, None).unwrap());
            let want = |t: f64| base.at(t) * (1.0 + 0.1 * hit.lift(t));
            let (gap, t) = worst(&out.transform.scale, want);
            assert!(gap < 2e-4, "{base:?} is off by {gap} at {t} s");
        }
        let still = clip(Anim::one());
        let out = after(&still, &punch(&still, &[1.0], 0.1, 0.3, None).unwrap());
        let Anim::Keys(k) = &out.transform.scale else {
            panic!("scale is keyed");
        };
        assert_eq!(k.len(), 4, "a still clip only gets the hit's keys: {k:?}");
        // An in_out push-in goes on as its own in and out halves around it.
        let c = clip(keys(&[(0.0, 1.0, Ease::InOut), (2.0, 1.2, Ease::Linear)]));
        let out = after(&c, &punch(&c, &[1.0], 0.1, 0.3, None).unwrap());
        let Anim::Keys(k) = &out.transform.scale else {
            panic!("scale is keyed");
        };
        let end = k.iter().find(|k| near(k.t, 1.3));
        assert_eq!(k[0].ease, Ease::In, "{k:?}");
        assert_eq!(end.map(|k| k.ease), Some(Ease::Out), "{k:?}");
    }

    #[test]
    fn close_punches_keep_keys_in_order() {
        let c = clip(Anim::one());
        let out = after(&c, &punch(&c, &[0.5, 0.6, 0.62], 0.1, 0.22, None).unwrap());
        let Anim::Keys(keys) = &out.transform.scale else {
            panic!("scale is animated");
        };
        assert!(keys.windows(2).all(|w| w[0].t < w[1].t), "{keys:?}");
        for t in [0.5, 0.6, 0.62] {
            assert!(near(out.transform.scale.at(t), 1.1), "peak at {t}");
        }
        assert!(near(out.transform.scale.at(1.0), 1.0), "back to rest");
    }

    #[test]
    fn punch_into_a_point_moves_the_anchor_only_at_rest() {
        let c = clip(Anim::one());
        let ops = punch(&c, &[1.0, 3.0], 0.2, 0.3, Some((0.8, 0.25))).unwrap();
        let out = after(&c, &ops);
        let tr = &out.transform;
        assert!(near(tr.anchor_x.at(1.1), 0.8) && near(tr.anchor_y.at(1.1), 0.25));
        assert!(near(tr.anchor_x.at(3.0), 0.8), "second punch too");
        assert!(near(tr.anchor_x.at(2.0), 0.5), "back between punches");
        let Anim::Keys(keys) = &tr.anchor_x else {
            panic!("anchor is keyed");
        };
        for k in keys {
            assert_eq!(k.ease, Ease::Hold);
            let before = tr.scale.at(k.t - 1e-4);
            assert!(near(before, 1.0) && near(tr.scale.at(k.t), 1.0), "{k:?}");
        }
        let again = after(
            &out,
            &punch(&out, &[2.0], 0.2, 0.3, Some((0.1, 0.9))).unwrap(),
        );
        assert!(
            near(again.transform.anchor_x.at(2.1), 0.1),
            "a later punch adds on"
        );
        assert!(
            near(again.transform.anchor_x.at(1.1), 0.8),
            "the first one stays"
        );
    }

    #[test]
    fn punch_into_a_point_refuses_when_the_anchor_would_jump() {
        let c = clip(Anim::Const(1.3));
        let err = punch(&c, &[1.0], 0.1, 0.3, Some((0.5, 0.5))).unwrap_err();
        let msg = err.to_string();
        assert!(msg.contains("clip c1 is at scale 1.300"), "{msg}");
        assert!(msg.contains("without a point"), "{msg}");
        assert!(punch(&c, &[1.0], 0.1, 0.3, None).is_ok());
    }

    #[test]
    fn shake_spikes_and_settles() {
        let c = clip(Anim::one());
        let out = after(&c, &[shake(&c, &[1.0], 0.015, 0.35)]);
        let s = &out.transform.shake;
        assert!(near(s.at(0.5), 0.0) && near(s.at(1.0), 0.015));
        assert!(s.at(1.1) > 0.0 && s.at(1.1) < 0.015, "eases out");
        assert!(near(s.at(1.35), 0.0) && near(s.at(3.0), 0.0));
        let twice = after(&out, &[shake(&out, &[1.0], 0.015, 0.35)]);
        assert!(near(twice.transform.shake.at(1.0), 0.015), "no stacking");
        let close = after(&c, &[shake(&c, &[1.0, 1.1], 0.015, 0.35)]);
        let hits = [1.0, 1.1].map(|at| Hit::new(at, SHAKE_RISE, 0.35));
        let want = |t: f64| 0.015 * hits[0].lift(t).max(hits[1].lift(t));
        let (gap, t) = worst(&close.transform.shake, want);
        assert!(gap < 2e-4, "overlapping hits are off by {gap} at {t} s");
        let mut shaky = clip(Anim::one());
        shaky.transform.shake = Anim::Const(0.01);
        let out = after(&shaky, &[shake(&shaky, &[1.0], 0.015, 0.35)]);
        let want = |t: f64| (0.015 * hits[0].lift(t)).max(0.01);
        let (gap, t) = worst(&out.transform.shake, want);
        assert!(
            gap < 2e-4,
            "a hit on a shaking clip is off by {gap} at {t} s"
        );
    }
}
