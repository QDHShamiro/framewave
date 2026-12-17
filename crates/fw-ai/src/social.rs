//! Fast social-media edits: cut to the beat, zoom punches, flashes, shake
//! on the drop. Two looks: `clean` (calm, modern) and `full` (all-out
//! energy edit).

use std::collections::BTreeMap;
use std::path::Path;

use anyhow::{Result, bail};
use fw_core::{Anim, Clip, ClipKind, Ease, Key, Op, Project, TrackKind};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

use crate::Beats;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema, Default)]
#[serde(rename_all = "snake_case")]
pub enum Look {
    /// Cuts on the beat, small zoom punches, soft grade.
    #[default]
    Clean,
    /// Punch on every beat, flash cuts, shake and glitch on drops.
    Full,
    /// Pieces of two beats, each one shoots in fast and lands on normal speed.
    Velocity,
    /// Punch on every beat, whip cuts, montage speed curves, shake on drops.
    Montage,
    /// Calm hard cuts, dark contrast grade, vignette and grain.
    Cine,
}

impl std::str::FromStr for Look {
    type Err = anyhow::Error;
    fn from_str(s: &str) -> Result<Self> {
        match s {
            "clean" => Ok(Look::Clean),
            "full" | "full-power" | "full_power" => Ok(Look::Full),
            "velocity" => Ok(Look::Velocity),
            "montage" => Ok(Look::Montage),
            "cine" | "cinematic" => Ok(Look::Cine),
            _ => bail!("look must be clean, full, velocity, montage or cine"),
        }
    }
}

/// Media clip on the top-most video track that shows at `t`.
fn clip_at(p: &Project, t: f64) -> Option<&Clip> {
    p.tracks
        .iter()
        .rev()
        .filter(|tr| tr.kind == TrackKind::Video && !tr.hidden)
        .flat_map(|tr| tr.clips.iter())
        .find(|c| c.kind() == ClipKind::Media && c.contains(t))
}

/// Zoom punch keyframes: jump to `1 + amount` on each beat, ease back.
pub fn punch_ops(p: &Project, times: &[f64], amount: f64) -> Vec<Op> {
    let mut per_clip: BTreeMap<String, Vec<f64>> = BTreeMap::new();
    for &t in times {
        if let Some(c) = clip_at(p, t) {
            per_clip.entry(c.id.clone()).or_default().push(t - c.start);
        }
    }
    let mut ops = Vec::new();
    for (id, locals) in per_clip {
        let Some(c) = p.clip(&id) else { continue };
        let base = c.transform.scale.at(0.0);
        let mut keys = vec![Key {
            t: 0.0,
            v: base,
            ease: Ease::Linear,
        }];
        for l in locals {
            let l = crate::round(l);
            if l > 0.02 {
                keys.push(Key {
                    t: crate::round(l - 0.02),
                    v: base,
                    ease: Ease::Linear,
                });
            }
            if keys.last().is_some_and(|k| k.t >= l) {
                keys.pop();
            }
            keys.push(Key {
                t: l,
                v: base * (1.0 + amount),
                ease: Ease::Out,
            });
            keys.push(Key {
                t: crate::round(l + 0.22),
                v: base,
                ease: Ease::Linear,
            });
        }
        keys.dedup_by(|b, a| (a.t - b.t).abs() < 1e-6);
        keys.retain(|k| k.t <= c.duration);
        let value = serde_json::to_value(Anim::Keys(keys)).unwrap_or_default();
        ops.push(Op::Set {
            clip: id,
            path: "transform.scale".into(),
            value,
        });
    }
    ops
}

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
pub struct BeatCutOptions {
    /// Cut every n beats (1 = every beat, 2 = every other beat ...).
    #[serde(default = "two")]
    pub every: usize,
    /// Timeline range to fill; `to` = end of the beats.
    #[serde(default)]
    pub from: f64,
    #[serde(default)]
    pub to: Option<f64>,
    /// Skip this much at the start of each source (intros, slates).
    #[serde(default)]
    pub skip: f64,
}

fn two() -> usize {
    2
}

impl Default for BeatCutOptions {
    fn default() -> Self {
        BeatCutOptions {
            every: 2,
            from: 0.0,
            to: None,
            skip: 0.0,
        }
    }
}

/// Lays `sources` on the first empty video track (or a new one), one shot per beat section, cycling
/// through the sources and moving forward in each so no shot repeats.
pub fn beatcut_ops(
    p: &Project,
    base: &Path,
    sources: &[String],
    beats: &Beats,
    o: &BeatCutOptions,
) -> Result<Vec<Op>> {
    if sources.is_empty() {
        bail!("give at least one video to cut");
    }
    let to =
        o.to.unwrap_or_else(|| beats.beats.last().copied().unwrap_or(0.0));
    let mut cuts = beats.pick(o.every, 0, o.from, to);
    if cuts.first().is_none_or(|c| *c > o.from + 0.01) {
        cuts.insert(0, o.from);
    }
    cuts.push(to);
    cuts.dedup_by(|b, a| *b - *a < 0.05);
    let mut lens = Vec::new();
    for s in sources {
        let info = fw_media::probe(&fw_media::resolve(base, s))?;
        lens.push(if info.still {
            f64::INFINITY
        } else {
            info.duration
        });
    }
    let mut pos: Vec<f64> = vec![o.skip; sources.len()];
    let (track, mut ops) = match p
        .tracks
        .iter()
        .find(|t| t.kind == TrackKind::Video && t.clips.is_empty())
    {
        Some(t) => (t.id.clone(), Vec::new()),
        None => {
            let id = p.next_track_id(TrackKind::Video);
            (
                id.clone(),
                vec![Op::AddTrack {
                    kind: TrackKind::Video,
                    id: Some(id),
                    index: None,
                }],
            )
        }
    };
    for (k, w) in cuts.windows(2).enumerate() {
        let (a, b) = (w[0], w[1]);
        let s = k % sources.len();
        let len = b - a;
        if pos[s] + len > lens[s] {
            pos[s] = if lens[s] > len + o.skip { o.skip } else { 0.0 };
        }
        let mut clip = Clip::media(sources[s].clone(), crate::round(a), crate::round(len));
        clip.in_point = crate::round(pos[s].min((lens[s] - len).max(0.0)));
        clip.transform.fit = fw_core::Fit::Cover;
        pos[s] += len;
        ops.push(Op::AddClip {
            track: track.clone(),
            clip,
        });
    }
    Ok(ops)
}

/// Ops for a look: punches, flash cuts, drop effects, grade.
pub fn look_ops(p: &Project, beats: &Beats, look: Look) -> Result<Vec<Op>> {
    let (every, amount) = match look {
        Look::Clean => (2, 0.04),
        Look::Full => (1, 0.09),
        Look::Velocity => return crate::looks::velocity(p, beats),
        Look::Montage => return crate::looks::montage(p, beats),
        Look::Cine => return Ok(crate::looks::cine(p)),
    };
    let end = p.duration();
    let mut ops = Vec::new();
    ops.extend(punch_ops(p, &beats.pick(every, 0, 0.0, end), amount));
    let clips: Vec<&Clip> = p
        .tracks
        .iter()
        .filter(|t| t.kind == TrackKind::Video)
        .flat_map(|t| t.clips.iter())
        .filter(|c| c.kind() == ClipKind::Media)
        .collect();
    for c in &clips {
        let grade = match look {
            Look::Clean => [("contrast", 1.06), ("saturation", 1.08)],
            _ => [("contrast", 1.15), ("saturation", 1.25)],
        };
        let params = grade
            .iter()
            .map(|(k, v)| (k.to_string(), Anim::Const(*v)))
            .collect();
        ops.push(Op::AddEffect {
            clip: c.id.clone(),
            plugin: "grade".into(),
            params,
        });
    }
    if look == Look::Full {
        for c in &clips {
            let on_beat = beats.snap(c.start, 0.08).is_some();
            if c.start > 0.05 && on_beat && c.transition.is_none() {
                ops.push(Op::SetTransition {
                    clip: c.id.clone(),
                    plugin: "flash".into(),
                    duration: 0.16,
                    params: BTreeMap::new(),
                });
            }
        }
        for &d in &beats.drops {
            let Some(c) = clip_at(p, d) else { continue };
            let l = d - c.start;
            let spike = |peak: f64, len: f64| {
                Anim::Keys(vec![
                    Key {
                        t: 0.0,
                        v: 0.0,
                        ease: Ease::Hold,
                    },
                    Key {
                        t: crate::round((l - 0.01).max(0.0)),
                        v: 0.0,
                        ease: Ease::Linear,
                    },
                    Key {
                        t: crate::round(l),
                        v: peak,
                        ease: Ease::Out,
                    },
                    Key {
                        t: crate::round(l + len),
                        v: 0.0,
                        ease: Ease::Linear,
                    },
                ])
            };
            ops.push(Op::AddEffect {
                clip: c.id.clone(),
                plugin: "shake".into(),
                params: [("amount".to_string(), spike(1.0, 0.6))]
                    .into_iter()
                    .collect(),
            });
            ops.push(Op::AddEffect {
                clip: c.id.clone(),
                plugin: "glitch".into(),
                params: [("amount".to_string(), spike(0.8, 0.3))]
                    .into_iter()
                    .collect(),
            });
        }
    }
    Ok(ops)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn project() -> Project {
        let p = Project::with_size(1080, 1920, 30.0);
        assert!(p.track("v1").is_some());
        let mut ed = fw_core::Editor::new(p);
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

    #[test]
    fn punches_land_on_beats() {
        let p = project();
        let ops = punch_ops(&p, &[0.5, 1.0, 2.5], 0.1);
        assert_eq!(ops.len(), 2);
        let mut ed = fw_core::Editor::new(p);
        ed.edit(&ops).unwrap();
        let c = &ed.project().tracks[0].clips[0];
        assert!((c.transform.scale.at(0.5) - 1.1).abs() < 1e-9);
        assert!((c.transform.scale.at(0.3) - 1.0).abs() < 1e-9);
        assert!((c.transform.scale.at(0.8) - 1.0).abs() < 1e-9);
    }

    #[test]
    fn full_look_applies_cleanly() {
        let p = project();
        let ops = look_ops(&p, &beats(), Look::Full).unwrap();
        let mut ed = fw_core::Editor::new(p);
        ed.edit(&ops).unwrap();
        let pr = ed.project();
        let b = &pr.tracks[0].clips[1];
        assert_eq!(
            b.transition.as_ref().map(|t| t.plugin.as_str()),
            Some("flash")
        );
        assert!(b.effects.iter().any(|e| e.plugin == "shake"));
        let errors: Vec<_> = fw_core::validate(pr)
            .into_iter()
            .filter(|i| i.level == fw_core::Level::Error)
            .collect();
        assert!(errors.is_empty(), "{errors:?}");
    }
}
