//! TikTok edit looks on top of the beat: `velocity` (pieces of two beats,
//! each one shoots in fast and lands on normal speed), `montage` (punch on
//! every beat, whip cuts, montage speed curves, shake on drops) and `cine`
//! (calm hard cuts, dark contrast grade, grain).

use std::collections::BTreeMap;

use anyhow::Result;
use fw_core::{Anim, Clip, ClipKind, Editor, Op, Project, Ramp, TrackKind};

use crate::beats::Beats;
use crate::social::punch_ops;

/// Applies ops to a copy so later steps see the new clips; returns all ops
/// in order (clip ids are deterministic, so they replay the same way).
struct Sim {
    ed: Editor,
    ops: Vec<Op>,
}

impl Sim {
    fn new(p: &Project) -> Self {
        Sim {
            ed: Editor::new(p.clone()),
            ops: Vec::new(),
        }
    }

    fn push(&mut self, ops: Vec<Op>) -> Result<()> {
        if ops.is_empty() {
            return Ok(());
        }
        self.ed.edit(&ops)?;
        self.ops.extend(ops);
        Ok(())
    }

    fn p(&self) -> &Project {
        self.ed.project()
    }
}

fn media(p: &Project) -> Vec<Clip> {
    p.tracks
        .iter()
        .filter(|t| t.kind == TrackKind::Video && !t.hidden)
        .flat_map(|t| t.clips.iter())
        .filter(|c| c.kind() == ClipKind::Media)
        .cloned()
        .collect()
}

fn effect(clip: &str, plugin: &str, params: &[(&str, f64)]) -> Op {
    Op::AddEffect {
        clip: clip.into(),
        plugin: plugin.into(),
        params: params
            .iter()
            .map(|(k, v)| (k.to_string(), Anim::Const(*v)))
            .collect(),
    }
}

/// Speed curve for a whole clip that keeps its length and shows the same
/// amount of footage (base speed scaled so the mean stays 1).
fn curve_op(c: &Clip, r: Ramp, strength: f64) -> Op {
    let base = c.speed.at(0.0).max(0.01) / r.mean(strength);
    Op::Set {
        clip: c.id.clone(),
        path: "speed".into(),
        value: serde_json::to_value(r.keys(c.duration, base, strength)).unwrap_or_default(),
    }
}

/// A short camera shake on each drop, on the clip that shows there: it
/// hits `peak` (a fraction of the canvas width) and settles in 0.35 s.
pub(crate) fn drop_shake(p: &Project, beats: &Beats, peak: f64) -> Vec<Op> {
    crate::camera::by_clip(p, &beats.drops)
        .into_iter()
        .map(|(c, at)| crate::camera::shake(c, &at, peak, 0.35))
        .collect()
}

/// Velocity edit: cut every media clip into pieces of two beats; each piece
/// starts fast and lands on normal speed (CapCut "flash in" curve).
pub fn velocity(p: &Project, beats: &Beats) -> Result<Vec<Op>> {
    let mut sim = Sim::new(p);
    let grade: Vec<Op> = media(p)
        .iter()
        .map(|c| effect(&c.id, "grade", &[("contrast", 1.12), ("saturation", 1.15)]))
        .collect();
    sim.push(grade)?;
    let cuts = beats.pick(2, 0, 0.0, p.duration());
    for c in media(sim.p()) {
        let at: Vec<Op> = cuts
            .iter()
            .filter(|&&t| t > c.start + 0.2 && t < c.end() - 0.2)
            .map(|&t| Op::Split {
                clip: c.id.clone(),
                at: crate::beats::cut_time(t, p.settings.fps, 0),
            })
            .rev()
            .collect();
        sim.push(at)?;
    }
    let curves = media(sim.p())
        .iter()
        .filter(|c| c.duration >= 0.3)
        .map(|c| curve_op(c, Ramp::FlashIn, 1.0))
        .collect();
    sim.push(curves)?;
    let punch = punch_ops(sim.p(), &beats.pick(2, 0, 0.0, p.duration()), 0.05, None)?;
    sim.push(punch)?;
    Ok(sim.ops)
}

/// Montage edit: punch on every beat, whip into clips cut on the beat,
/// montage speed curves, strong grade, shake on drops.
pub fn montage(p: &Project, beats: &Beats) -> Result<Vec<Op>> {
    let mut sim = Sim::new(p);
    let mut ops = Vec::new();
    for c in media(p) {
        ops.push(effect(
            &c.id,
            "grade",
            &[("contrast", 1.18), ("saturation", 1.2), ("vignette", 0.25)],
        ));
        if c.duration >= 1.0 {
            ops.push(curve_op(&c, Ramp::Montage, 0.6));
        }
        if c.start > 0.05 && c.transition.is_none() && beats.snap(c.start, 0.08).is_some() {
            ops.push(Op::SetTransition {
                clip: c.id.clone(),
                plugin: "whip".into(),
                duration: 0.2,
                params: BTreeMap::new(),
            });
        }
    }
    sim.push(ops)?;
    let punch = punch_ops(sim.p(), &beats.pick(1, 0, 0.0, p.duration()), 0.07, None)?;
    sim.push(punch)?;
    let shake = drop_shake(sim.p(), beats, 0.02);
    sim.push(shake)?;
    Ok(sim.ops)
}

/// Cinematic edit: no punches, hard cuts, darker contrast grade, slightly
/// cool, vignette and grain.
pub fn cine(p: &Project) -> Vec<Op> {
    media(p)
        .iter()
        .flat_map(|c| {
            [
                effect(
                    &c.id,
                    "grade",
                    &[
                        ("exposure", -0.08),
                        ("contrast", 1.22),
                        ("saturation", 0.88),
                        ("temperature", -0.12),
                        ("vignette", 0.35),
                    ],
                ),
                effect(&c.id, "grain", &[("amount", 0.05)]),
            ]
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn project() -> Project {
        let mut ed = Editor::new(Project::with_size(1080, 1920, 30.0));
        ed.edit(&[
            Op::AddClip {
                track: "v1".into(),
                clip: Clip::media("a.mp4", 0.0, 2.0),
            },
            Op::AddClip {
                track: "v1".into(),
                clip: Clip::media("b.mp4", 2.0, 2.0),
            },
        ])
        .unwrap();
        ed.into_project()
    }

    fn beats() -> Beats {
        Beats {
            bpm: 120.0,
            beats: (0..8).map(|i| i as f64 * 0.5).collect(),
            drops: vec![2.0],
            ..Default::default()
        }
    }

    fn apply(p: &Project, ops: &[Op]) -> Project {
        let mut ed = Editor::new(p.clone());
        ed.edit(ops).unwrap();
        let out = ed.into_project();
        let errors: Vec<_> = fw_core::validate(&out)
            .into_iter()
            .filter(|i| i.level == fw_core::Level::Error)
            .collect();
        assert!(errors.is_empty(), "{errors:?}");
        out
    }

    #[test]
    fn velocity_cuts_every_two_beats_and_ramps_each_piece() {
        let p = project();
        let out = apply(&p, &velocity(&p, &beats()).unwrap());
        let clips = media(&out);
        assert_eq!(clips.len(), 4, "two clips, cut once each at 1 s and 3 s");
        for c in &clips {
            assert!(c.speed.at(0.0) > 1.5, "{} starts fast", c.id);
            assert!(c.speed.at(c.duration) < c.speed.at(0.0));
            let used = c.speed.integral(c.duration);
            assert!((used - c.duration).abs() < 0.02, "same footage as before");
            assert!(c.effects.iter().any(|e| e.plugin == "grade"));
        }
        assert!((out.duration() - 4.0).abs() < 1e-6, "length unchanged");
    }

    #[test]
    fn montage_whips_punches_and_shakes() {
        let p = project();
        let out = apply(&p, &montage(&p, &beats()).unwrap());
        let b = out.clip("c2").unwrap();
        assert_eq!(
            b.transition.as_ref().map(|t| t.plugin.as_str()),
            Some("whip")
        );
        assert!(b.effects.iter().all(|e| e.plugin != "shake"));
        assert!(
            (b.transform.shake.at(0.0) - 0.02).abs() < 1e-9,
            "shake on the drop"
        );
        assert!(matches!(b.transform.scale, Anim::Keys(_)));
        assert!(matches!(b.speed, Anim::Keys(_)));
    }

    #[test]
    fn cine_grades_without_moving_anything() {
        let p = project();
        let out = apply(&p, &cine(&p));
        for c in media(&out) {
            assert_eq!(c.effects.len(), 2);
            assert_eq!(c.transform.scale, Anim::Const(1.0));
        }
    }

    #[test]
    fn no_look_pushes_a_plugin_past_its_range() {
        let plugins = fw_plugins::Registry::builtin();
        let check = |look: &str, plugin: &str, id: &str, v: f64| {
            let manifest = &plugins.get(plugin).expect("built-in plugin").manifest;
            let param = manifest.params.iter().find(|q| q.id == id).unwrap();
            let (lo, hi) = (param.min.unwrap_or(f64::MIN), param.max.unwrap_or(f64::MAX));
            assert!((lo..=hi).contains(&v), "{look}: {plugin}.{id} = {v}");
        };
        let p = project();
        for look in ["clean", "full", "velocity", "montage", "cine"] {
            for op in crate::social::look_ops(&p, &beats(), look.parse().unwrap()).unwrap() {
                match op {
                    Op::AddEffect { plugin, params, .. } => {
                        for (id, a) in &params {
                            let keys = match a {
                                Anim::Const(v) => vec![*v],
                                Anim::Keys(keys) => keys.iter().map(|k| k.v).collect(),
                            };
                            keys.into_iter().for_each(|v| check(look, &plugin, id, v));
                        }
                    }
                    Op::SetTransition { plugin, params, .. } => {
                        params
                            .iter()
                            .for_each(|(id, v)| check(look, &plugin, id, *v));
                    }
                    _ => {}
                }
            }
        }
    }
}
