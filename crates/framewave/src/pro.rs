//! Pro edit tools: `slip` (other footage, same place), `roll` (move the cut
//! between two clips), `style` (copy the look of one clip to others) and
//! `detach` (audio of a video on its own track, for J and L cuts).

use std::path::PathBuf;

use anyhow::{Result, bail};
use clap::Args;
use fw_core::{Clip, ClipKind, Op, Project, TrackKind};
use schemars::JsonSchema;
use serde::Deserialize;
use serde_json::{Value, json};

use crate::edit::run_ops;
use crate::store::Doc;

const MIN: f64 = 0.05;

fn clip<'a>(p: &'a Project, id: &str) -> Result<&'a Clip> {
    p.clip(id).ok_or_else(|| anyhow::anyhow!("no clip {id}"))
}

/// Slip a clip: show earlier or later footage in the same spot on the
/// timeline (start and length stay).
#[derive(Debug, Args, Deserialize, JsonSchema)]
pub struct SlipArgs {
    /// Project file (`*.fw.json`).
    pub project: PathBuf,
    /// Clip id.
    pub clip: String,
    /// Seconds of source to move by (negative = earlier footage).
    #[arg(allow_negative_numbers = true)]
    pub by: f64,
}

pub fn slip(a: SlipArgs) -> Result<Value> {
    let doc = Doc::open(&a.project)?;
    let c = clip(&doc.project, &a.clip)?;
    if c.kind() != ClipKind::Media {
        bail!("{} is not a video or audio clip", a.clip);
    }
    let to = c.in_point + a.by;
    if to < -1e-9 {
        bail!(
            "{} starts {:.3}s into its source; it can slip back at most that far",
            a.clip,
            c.in_point
        );
    }
    let op = Op::Set {
        clip: a.clip.clone(),
        path: "in".into(),
        value: json!(fw_ai::round(to.max(0.0))),
    };
    run_ops(&a.project, &[op], "slip")
}

/// Roll edit: move the cut between a clip and the one right after it on
/// the same track. One gets longer, the other shorter; nothing else moves.
#[derive(Debug, Args, Deserialize, JsonSchema)]
pub struct RollArgs {
    /// Project file (`*.fw.json`).
    pub project: PathBuf,
    /// Clip id of the left clip (the cut is at its end).
    pub clip: String,
    /// Seconds to move the cut by (negative = earlier).
    #[arg(allow_negative_numbers = true)]
    pub by: f64,
}

/// Ops for a roll edit of the cut at the end of `id`.
pub fn roll_ops(p: &Project, id: &str, by: f64) -> Result<Vec<Op>> {
    let (ti, ci) = p
        .find_clip(id)
        .ok_or_else(|| anyhow::anyhow!("no clip {id}"))?;
    let left = &p.tracks[ti].clips[ci];
    let end = left.end();
    let Some(right) = p.tracks[ti]
        .clips
        .iter()
        .find(|o| o.id != id && (o.start - end).abs() < 1e-3)
    else {
        bail!("no clip starts right where {id} ends; roll needs two touching clips");
    };
    let cut = end + by;
    if cut < left.start + MIN || cut > right.end() - MIN {
        bail!(
            "the cut must stay between {:.3}s and {:.3}s",
            left.start + MIN,
            right.end() - MIN
        );
    }
    if by < 0.0
        && right.kind() == ClipKind::Media
        && right.in_point + by * right.speed.at(0.0) < -1e-6
    {
        bail!(
            "{} has only {:.3}s of footage before its start",
            right.id,
            right.in_point
        );
    }
    let cut = fw_ai::round(cut);
    let grow_left = Op::Trim {
        clip: id.to_string(),
        start: None,
        end: Some(cut),
    };
    let move_right = Op::Trim {
        clip: right.id.clone(),
        start: Some(cut),
        end: None,
    };
    // Shrink first so the two clips never overlap in between.
    Ok(if by > 0.0 {
        vec![move_right, grow_left]
    } else {
        vec![grow_left, move_right]
    })
}

pub fn roll(a: RollArgs) -> Result<Value> {
    let doc = Doc::open(&a.project)?;
    let ops = roll_ops(&doc.project, &a.clip, a.by)?;
    run_ops(&a.project, &ops, "roll")
}

/// Copy the look of one clip to other clips (like paste attributes):
/// transform, effects, animation, blend mode and text style by default.
#[derive(Debug, Args, Deserialize, JsonSchema)]
pub struct StyleArgs {
    /// Project file (`*.fw.json`).
    pub project: PathBuf,
    /// Clip to copy from.
    pub from: String,
    /// Clips to paste onto.
    #[arg(required = true)]
    pub to: Vec<String>,
    /// Parts to copy: transform, effects, animate, blend, text, speed,
    /// volume, fades (default: transform, effects, animate, blend, text).
    #[arg(long, value_delimiter = ',')]
    #[serde(default)]
    pub only: Vec<String>,
}

const PARTS: [&str; 8] = [
    "transform",
    "effects",
    "animate",
    "blend",
    "text",
    "speed",
    "volume",
    "fades",
];
const DEFAULT_PARTS: [&str; 5] = ["transform", "effects", "animate", "blend", "text"];

/// Ops that copy `parts` of clip `from` onto each clip in `to`.
pub fn style_ops(p: &Project, from: &str, to: &[String], parts: &[String]) -> Result<Vec<Op>> {
    let src = clip(p, from)?;
    let parts: Vec<&str> = if parts.is_empty() {
        DEFAULT_PARTS.to_vec()
    } else {
        parts.iter().map(String::as_str).collect()
    };
    if let Some(bad) = parts.iter().find(|x| !PARTS.contains(x)) {
        bail!("unknown part {bad:?}; use: {}", PARTS.join(", "));
    }
    let mut ops = Vec::new();
    for id in to {
        let dst = clip(p, id)?;
        if dst.id == src.id {
            continue;
        }
        let mut set = |path: &str, value: Value| {
            ops.push(Op::Set {
                clip: id.clone(),
                path: path.into(),
                value,
            })
        };
        for part in &parts {
            match *part {
                "transform" => set("transform", serde_json::to_value(&src.transform)?),
                "effects" => set("effects", serde_json::to_value(&src.effects)?),
                "animate" => set("animate", serde_json::to_value(&src.animate)?),
                "blend" => set("blend", serde_json::to_value(src.blend)?),
                "speed" => set("speed", serde_json::to_value(&src.speed)?),
                "volume" => set("volume", serde_json::to_value(&src.volume)?),
                "fades" => {
                    set("fade_in", json!(src.fade_in));
                    set("fade_out", json!(src.fade_out));
                }
                "text" => {
                    // Text style only between text clips; the words stay.
                    if let (Some(s), Some(d)) = (&src.text, &dst.text) {
                        let mut v = serde_json::to_value(s)?;
                        v["content"] = json!(d.content);
                        set("text", v);
                    }
                }
                _ => {}
            }
        }
    }
    Ok(ops)
}

pub fn style(a: StyleArgs) -> Result<Value> {
    let doc = Doc::open(&a.project)?;
    let ops = style_ops(&doc.project, &a.from, &a.to, &a.only)?;
    if ops.is_empty() {
        bail!("nothing to copy");
    }
    run_ops(&a.project, &ops, "style")
}

/// Detach the sound of a video clip onto an audio track (the video gets
/// muted). Trim or roll the audio clip on its own for J and L cuts.
#[derive(Debug, Args, Deserialize, JsonSchema)]
pub struct DetachArgs {
    /// Project file (`*.fw.json`).
    pub project: PathBuf,
    /// Video clip id.
    pub clip: String,
}

/// Ops that put the sound of `id` on a free audio track and mute the video.
pub fn detach_ops(p: &Project, id: &str) -> Result<Vec<Op>> {
    let (ti, _) = p
        .find_clip(id)
        .ok_or_else(|| anyhow::anyhow!("no clip {id}"))?;
    let c = clip(p, id)?;
    if p.tracks[ti].kind != TrackKind::Video || c.kind() != ClipKind::Media {
        bail!("{id} is not a video clip");
    }
    if c.muted {
        bail!("{id} is already muted (its sound may be detached already)");
    }
    let free = p.tracks.iter().find(|t| {
        t.kind == TrackKind::Audio
            && t.clips
                .iter()
                .all(|o| o.end() <= c.start + 1e-6 || o.start >= c.end() - 1e-6)
    });
    let mut ops = Vec::new();
    let track = match free {
        Some(t) => t.id.clone(),
        None => {
            let tid = p.next_track_id(TrackKind::Audio);
            ops.push(Op::AddTrack {
                kind: TrackKind::Audio,
                id: Some(tid.clone()),
                index: None,
            });
            tid
        }
    };
    let mut audio = Clip::media(c.src.clone().unwrap_or_default(), c.start, c.duration);
    audio.in_point = c.in_point;
    audio.speed = c.speed.clone();
    audio.volume = c.volume.clone();
    audio.fade_in = c.fade_in;
    audio.fade_out = c.fade_out;
    ops.push(Op::AddClip { track, clip: audio });
    ops.push(Op::Set {
        clip: id.to_string(),
        path: "muted".into(),
        value: json!(true),
    });
    Ok(ops)
}

pub fn detach(a: DetachArgs) -> Result<Value> {
    let doc = Doc::open(&a.project)?;
    let ops = detach_ops(&doc.project, &a.clip)?;
    run_ops(&a.project, &ops, "detach audio")
}

#[cfg(test)]
mod tests {
    use super::*;
    use fw_core::{Anim, Editor};

    fn project() -> Project {
        let mut ed = Editor::new(Project::with_size(1920, 1080, 30.0));
        let mut a = Clip::media("a.mp4", 0.0, 2.0);
        a.in_point = 1.0;
        let mut b = Clip::media("b.mp4", 2.0, 3.0);
        b.in_point = 4.0;
        ed.edit(&[
            Op::AddClip {
                track: "v1".into(),
                clip: a,
            },
            Op::AddClip {
                track: "v1".into(),
                clip: b,
            },
        ])
        .unwrap();
        ed.into_project()
    }

    fn apply(p: Project, ops: &[Op]) -> Project {
        let mut ed = Editor::new(p);
        ed.edit(ops).unwrap();
        ed.into_project()
    }

    #[test]
    fn roll_moves_only_the_cut() {
        let p = project();
        let later = apply(p.clone(), &roll_ops(&p, "c1", 0.5).unwrap());
        let (a, b) = (later.clip("c1").unwrap(), later.clip("c2").unwrap());
        assert!((a.end() - 2.5).abs() < 1e-9 && (b.start - 2.5).abs() < 1e-9);
        assert!((b.end() - 5.0).abs() < 1e-9, "right edge stays");
        assert!((b.in_point - 4.5).abs() < 1e-9, "picture stays in place");
        let earlier = apply(p.clone(), &roll_ops(&p, "c1", -1.0).unwrap());
        assert!((earlier.clip("c2").unwrap().in_point - 3.0).abs() < 1e-9);
        assert!(roll_ops(&p, "c1", 3.5).is_err(), "cut past the next clip");
        assert!(roll_ops(&p, "c2", 0.5).is_err(), "nothing after c2");
    }

    #[test]
    fn style_copies_the_look_not_the_words() {
        let mut p = project();
        let mut ed = Editor::new(p.clone());
        ed.edit(&[
            Op::Set {
                clip: "c1".into(),
                path: "transform.scale".into(),
                value: json!(1.4),
            },
            Op::AddEffect {
                clip: "c1".into(),
                plugin: "grade".into(),
                params: Default::default(),
            },
        ])
        .unwrap();
        p = ed.into_project();
        let out = apply(
            p.clone(),
            &style_ops(&p, "c1", &["c2".into()], &[]).unwrap(),
        );
        let b = out.clip("c2").unwrap();
        assert_eq!(b.transform.scale, Anim::Const(1.4));
        assert_eq!(b.effects.len(), 1);
        assert!((b.in_point - 4.0).abs() < 1e-9, "footage untouched");
        assert!(style_ops(&p, "c1", &["c2".into()], &["nope".into()]).is_err());
    }

    #[test]
    fn detach_puts_sound_on_an_audio_track() {
        let p = project();
        let out = apply(p.clone(), &detach_ops(&p, "c2").unwrap());
        let v = out.clip("c2").unwrap();
        assert!(v.muted);
        let (ti, _) = out
            .tracks
            .iter()
            .enumerate()
            .flat_map(|(ti, t)| t.clips.iter().map(move |c| (ti, c)))
            .find(|(_, c)| c.id != "c1" && c.id != "c2")
            .map(|(ti, c)| (ti, c.clone()))
            .unwrap();
        let a = out.tracks[ti]
            .clips
            .iter()
            .find(|c| c.src.as_deref() == Some("b.mp4"))
            .unwrap();
        assert_eq!(out.tracks[ti].kind, TrackKind::Audio);
        assert!((a.start - 2.0).abs() < 1e-9 && (a.in_point - 4.0).abs() < 1e-9);
        assert!(detach_ops(&out, "c2").is_err(), "already detached");
    }
}
