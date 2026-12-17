//! Cutting videos to the beat: frame-exact cuts, faster cuts in builds and
//! drops, and every piece of footage shown once before anything repeats.

use std::collections::HashSet;
use std::path::Path;

use anyhow::{Result, anyhow, bail};
use fw_core::{Clip, Op, Project, TrackKind};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

use super::footage::Footage;
use crate::Beats;
use crate::beats::{SectionKind, cut_frame};

/// Cuts that would leave a shot shorter than this many frames are left out.
const MIN_FRAMES: i64 = 3;

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
pub struct BeatCutOptions {
    /// Cut every n beats (1 = every beat, 2 = every other beat ...).
    #[serde(default = "two")]
    pub every: usize,
    /// Shot lengths in beats, used in turn (`[2, 2, 1, 1]`); replaces `every`.
    #[serde(default)]
    pub pattern: Vec<usize>,
    /// Start cutting this many beats later.
    #[serde(default)]
    pub offset: usize,
    /// Start on the first bar start at or after `from`.
    #[serde(default)]
    pub downbeats: bool,
    /// When the song has a clear drop: cut twice as fast in builds and
    /// drops, and always cut on drops and section starts.
    #[serde(default = "yes")]
    pub sections: bool,
    /// Cut this many frames before each beat.
    #[serde(default)]
    pub early: u32,
    /// Keep the sound of the videos (muted by default).
    #[serde(default)]
    pub keep_audio: bool,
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

fn yes() -> bool {
    true
}

impl Default for BeatCutOptions {
    fn default() -> Self {
        BeatCutOptions {
            every: 2,
            pattern: Vec::new(),
            offset: 0,
            downbeats: false,
            sections: true,
            early: 0,
            keep_audio: false,
            from: 0.0,
            to: None,
            skip: 0.0,
        }
    }
}

/// What [`beatcut_ops`] made.
#[derive(Debug, Clone, Default)]
pub struct BeatCut {
    /// Ops that add the shots (and a video track when needed).
    pub ops: Vec<Op>,
    /// Timeline times where one shot ends and the next starts.
    pub cuts: Vec<f64>,
    /// Shot lengths in beats, used in turn.
    pub pattern: Vec<usize>,
    /// True when builds and drops were cut faster.
    pub sections: bool,
    /// Shots that show footage shown before; 0 while the footage lasts.
    pub repeats: usize,
}

/// Lays `sources` on the first empty video track (or a new one), one shot
/// per cut. Each cut sits on the frame at or before its beat, minus
/// `early` frames. Shots show footage not shown before, moving on to the
/// next source when one runs out; a still is one piece, and a file given
/// twice counts once. Only when all of it is used does the piece shown
/// longest ago come back (counted in `repeats`).
pub fn beatcut_ops(
    p: &Project,
    base: &Path,
    sources: &[String],
    beats: &Beats,
    o: &BeatCutOptions,
) -> Result<BeatCut> {
    let sources = unique(base, sources);
    let mut lens = Vec::new();
    for s in &sources {
        let info = fw_media::probe(&fw_media::resolve(base, s))?;
        lens.push(if info.still {
            f64::INFINITY
        } else {
            info.duration
        });
    }
    plan(p, &sources, &lens, beats, o)
}

/// `sources` in order, each file once, however its path is written
/// (`a.mp4`, `./a.mp4` or the full path).
fn unique(base: &Path, sources: &[String]) -> Vec<String> {
    let mut seen = HashSet::new();
    sources
        .iter()
        .filter(|s| {
            let path = fw_media::resolve(base, s);
            seen.insert(std::fs::canonicalize(&path).unwrap_or(path))
        })
        .cloned()
        .collect()
}

/// [`beatcut_ops`] with the source lengths known (infinite for stills).
fn plan(
    p: &Project,
    sources: &[String],
    lens: &[f64],
    beats: &Beats,
    o: &BeatCutOptions,
) -> Result<BeatCut> {
    if sources.is_empty() || sources.len() != lens.len() {
        bail!("give at least one video to cut");
    }
    let fps = p.settings.fps;
    let pattern = steps(o)?;
    let to =
        o.to.unwrap_or_else(|| beats.beats.last().copied().unwrap_or(0.0));
    let first = (o.from * fps - 1e-6).ceil().max(0.0) as i64;
    let end = (to * fps - 1e-6).ceil() as i64;
    if end <= first {
        bail!(
            "nothing to fill from {:.3}s to {to:.3}s; the range must be at least one frame long",
            o.from
        );
    }
    let sections = o.sections && beats.confident() && !beats.sections.is_empty();
    let hits: Vec<i64> = cut_beats(beats, o, &pattern, sections, to)?
        .into_iter()
        .map(|i| cut_frame(beats.beats[i], fps, o.early))
        .collect();
    let frames = keep_apart(first, end, &hits);
    let (track, mut ops) = video_track(p);
    let (shots, repeats) = lay(&frames, fps, sources, lens, o, &track);
    ops.extend(shots);
    Ok(BeatCut {
        ops,
        cuts: frames[1..frames.len() - 1]
            .iter()
            .map(|&f| f as f64 / fps)
            .collect(),
        pattern,
        sections,
        repeats,
    })
}

/// Shot lengths in beats: `pattern`, else `every`.
fn steps(o: &BeatCutOptions) -> Result<Vec<usize>> {
    if o.pattern.contains(&0) {
        bail!(
            "pattern steps are beats and must be 1 or more, got {:?}",
            o.pattern
        );
    }
    Ok(if o.pattern.is_empty() {
        vec![o.every.max(1)]
    } else {
        o.pattern.clone()
    })
}

/// True when beat `i` exists and lies in [from, to).
fn within(t: &[f64], i: usize, from: f64, to: f64) -> bool {
    t.get(i).is_some_and(|&x| x >= from - 1e-6 && x < to)
}

/// The beat to start cutting on: the first beat (or bar start) in
/// [from, to), then `offset` beats on. None when no beat is in range.
fn start_beat(b: &Beats, o: &BeatCutOptions, to: f64) -> Result<Option<usize>> {
    let t = &b.beats;
    let Some(first) = b.first_beat(o.from, false) else {
        return Ok(None);
    };
    if !within(t, first, o.from, to) {
        return Ok(None);
    }
    let start = if o.downbeats {
        b.first_beat(o.from, true)
            .filter(|&i| within(t, i, o.from, to))
            .ok_or_else(|| {
                anyhow!(
                    "no bar start between {:.3}s and {to:.3}s; leave out downbeats",
                    o.from
                )
            })?
    } else {
        first
    };
    if !within(t, start + o.offset, o.from, to) {
        let left = (start..t.len())
            .take_while(|&k| within(t, k, o.from, to))
            .count();
        bail!(
            "offset {} goes past the last beat before {to:.3}s; use an offset below {left}",
            o.offset
        );
    }
    Ok(Some(start + o.offset))
}

/// True when `t` lies in a build or a drop.
fn fast(b: &Beats, t: f64) -> bool {
    matches!(
        b.section_at(t),
        Some(SectionKind::Build | SectionKind::Drop)
    )
}

/// Beat indices to cut on in [from, to): `pattern` steps in turn from the
/// start beat, halved in builds and drops when `sections` is on. Sections
/// also put a cut on every drop and section start, where the pattern
/// starts over.
fn cut_beats(
    b: &Beats,
    o: &BeatCutOptions,
    pattern: &[usize],
    sections: bool,
    to: f64,
) -> Result<Vec<usize>> {
    let Some(mut i) = start_beat(b, o, to)? else {
        return Ok(Vec::new());
    };
    let t = &b.beats;
    let forced = if sections {
        forced_beats(b)
    } else {
        Vec::new()
    };
    let mut out: Vec<usize> = forced
        .iter()
        .copied()
        .filter(|&k| k < i && within(t, k, o.from, to))
        .collect();
    let mut k = 0;
    while within(t, i, o.from, to) {
        out.push(i);
        let step = pattern[k % pattern.len()];
        let step = if sections && fast(b, t[i]) {
            (step / 2).max(1)
        } else {
            step
        };
        let next = forced
            .iter()
            .copied()
            .find(|&f| f > i && f < i + step)
            .unwrap_or(i + step);
        k = if forced.contains(&next) { 0 } else { k + 1 };
        i = next;
    }
    out.sort_unstable();
    out.dedup();
    Ok(out)
}

/// Beat indices of the drops and of every section start but the first.
fn forced_beats(b: &Beats) -> Vec<usize> {
    let starts = b.sections.iter().skip(1).map(|s| s.from);
    let mut out: Vec<usize> = b
        .drops
        .iter()
        .copied()
        .chain(starts)
        .filter_map(|x| b.beats.iter().position(|&y| (y - x).abs() < 1e-6))
        .collect();
    out.sort_unstable();
    out.dedup();
    out
}

/// Shot boundaries from frame `first` to `end`: the cut frames `hits`
/// (in order), leaving out those that would make a shot shorter than
/// [`MIN_FRAMES`].
fn keep_apart(first: i64, end: i64, hits: &[i64]) -> Vec<i64> {
    let mut out = vec![first];
    for &f in hits {
        if out.last().is_some_and(|&l| f >= l + MIN_FRAMES) && f + MIN_FRAMES <= end {
            out.push(f);
        }
    }
    out.push(end);
    out
}

/// The first empty video track, or a new one and the op that adds it.
fn video_track(p: &Project) -> (String, Vec<Op>) {
    match p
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
    }
}

/// One shot on `track` between each pair of neighbouring `frames`, muted
/// unless `keep_audio`. Returns the ops and the number of repeated shots.
fn lay(
    frames: &[i64],
    fps: f64,
    sources: &[String],
    lens: &[f64],
    o: &BeatCutOptions,
    track: &str,
) -> (Vec<Op>, usize) {
    let mut footage = Footage::new(lens, o.skip);
    let ops = frames
        .windows(2)
        .map(|w| {
            let len = (w[1] - w[0]) as f64 / fps;
            let (s, at) = footage.take(len);
            let mut clip = Clip::media(sources[s].clone(), w[0] as f64 / fps, len);
            clip.in_point = at;
            clip.transform.fit = fw_core::Fit::Cover;
            clip.muted = !o.keep_audio;
            Op::AddClip {
                track: track.to_string(),
                clip,
            }
        })
        .collect();
    (ops, footage.repeats)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::beats::{Section, cut_time};

    /// 64 beats a little off 120 bpm, so they never sit on a frame:
    /// calm, a 2-bar build, a 4-bar drop and an outro.
    fn song() -> Beats {
        let beats: Vec<f64> = (0..64).map(|i| 0.3137 + 0.5013 * i as f64).collect();
        let at = |i: usize| beats[i];
        let part = |kind, from, to| Section { kind, from, to };
        let sections = vec![
            part(SectionKind::Calm, at(0), at(16)),
            part(SectionKind::Build, at(16), at(24)),
            part(SectionKind::Drop, at(24), at(40)),
            part(SectionKind::Outro, at(40), 0.3137 + 0.5013 * 64.0),
        ];
        let downbeats = beats.iter().copied().step_by(4).collect();
        let drops = vec![at(24)];
        Beats {
            bpm: 119.7,
            beats,
            downbeats,
            drops,
            drop_db: 12.0,
            sections,
            ..Default::default()
        }
    }

    fn clips(cut: &BeatCut) -> Vec<&Clip> {
        cut.ops
            .iter()
            .filter_map(|op| match op {
                Op::AddClip { clip, .. } => Some(clip),
                _ => None,
            })
            .collect()
    }

    fn run(fps: f64, lens: &[f64], o: &BeatCutOptions) -> BeatCut {
        let p = Project::with_size(1080, 1920, fps);
        let sources: Vec<String> = (0..lens.len()).map(|i| format!("s{i}.mp4")).collect();
        plan(&p, &sources, lens, &song(), o).unwrap()
    }

    /// Cuts per bar on beats `from..to` of [`song`] at 30 fps.
    fn per_bar(cut: &BeatCut, from: usize, to: usize) -> f64 {
        let beats = &song().beats[from..to];
        let on_beat = |c: f64| beats.iter().any(|&t| (0.0..1.0 / 30.0).contains(&(t - c)));
        let n = cut.cuts.iter().filter(|&&c| on_beat(c)).count();
        n as f64 * 4.0 / (to - from) as f64
    }

    #[test]
    fn cuts_are_whole_frames_at_or_before_the_beat() {
        let b = song();
        for fps in [30.0, 29.97, 60.0] {
            for early in [0, 2] {
                let o = BeatCutOptions {
                    early,
                    ..Default::default()
                };
                let cut = run(fps, &[1000.0], &o);
                let whole = |x: f64| ((x * fps) - (x * fps).round()).abs() < 1e-6;
                let shots = clips(&cut);
                assert_eq!(shots.len(), cut.cuts.len() + 1);
                for w in shots.windows(2) {
                    assert!((w[0].end() - w[1].start).abs() < 1e-9, "gap at {fps}");
                }
                for c in &shots {
                    assert!(whole(c.start) && whole(c.duration), "{fps}: {c:?}");
                }
                let lead = f64::from(early) / fps;
                for &c in &cut.cuts {
                    let ok = b.beats.iter().any(|&t| {
                        let d = t - c;
                        d >= -1e-9 && d < 1.0 / fps + lead + 1e-9
                    });
                    assert!(ok, "cut {c} is late or off the beat at {fps} fps");
                }
                let mut ed = fw_core::Editor::new(Project::with_size(1080, 1920, fps));
                ed.edit(&cut.ops).unwrap();
                let overlaps = fw_core::validate(ed.project())
                    .into_iter()
                    .filter(|i| i.message.contains("overlap"))
                    .count();
                assert_eq!(overlaps, 0);
            }
        }
    }

    #[test]
    fn builds_and_drops_cut_twice_as_fast() {
        let b = song();
        let o = BeatCutOptions {
            every: 4,
            offset: 1,
            ..Default::default()
        };
        let cut = run(30.0, &[1000.0], &o);
        assert!(cut.sections);
        for i in [16, 24, 40] {
            let want = cut_time(b.beats[i], 30.0, 0);
            assert!(
                cut.cuts.iter().any(|&c| (c - want).abs() < 1e-9),
                "no cut on beat {i}"
            );
        }
        let calm = per_bar(&cut, 0, 16);
        let build = per_bar(&cut, 16, 24);
        let drop = per_bar(&cut, 24, 40);
        assert!((calm - 1.0).abs() < 0.01, "calm {calm}");
        assert!((build - 2.0).abs() < 0.01, "build {build}");
        assert!((drop - 2.0).abs() < 0.01, "drop {drop}");
        let flat = run(
            30.0,
            &[1000.0],
            &BeatCutOptions {
                sections: false,
                ..o
            },
        );
        assert!(!flat.sections);
        let drop = per_bar(&flat, 24, 40);
        assert!((drop - 1.0).abs() < 0.01, "flat drop {drop}");
    }

    #[test]
    fn pattern_cycles_and_downbeats_start_on_a_bar() {
        let b = song();
        let o = BeatCutOptions {
            pattern: vec![2, 2, 1, 1],
            sections: false,
            ..Default::default()
        };
        let cut = run(30.0, &[1000.0], &o);
        let beat_of = |c: f64| {
            b.beats
                .iter()
                .position(|&t| t - c >= 0.0 && t - c < 1.0 / 30.0)
        };
        let idx: Vec<usize> = cut.cuts.iter().filter_map(|&c| beat_of(c)).collect();
        assert_eq!(idx.len(), cut.cuts.len());
        let steps: Vec<usize> = idx.windows(2).map(|w| w[1] - w[0]).take(8).collect();
        assert_eq!(steps, [2, 2, 1, 1, 2, 2, 1, 1]);
        let o = BeatCutOptions {
            from: 1.0,
            downbeats: true,
            ..Default::default()
        };
        let cut = run(30.0, &[1000.0], &o);
        assert!((cut.cuts[0] - cut_time(b.beats[4], 30.0, 0)).abs() < 1e-9);
        assert!((clips(&cut)[0].start - 1.0).abs() < 1e-9);
    }

    #[test]
    fn footage_never_repeats_while_it_lasts() {
        let o = BeatCutOptions {
            skip: 1.0,
            ..Default::default()
        };
        let cut = run(30.0, &[30.0, 20.0], &o);
        assert_eq!(cut.repeats, 0);
        let shots = clips(&cut);
        for (i, a) in shots.iter().enumerate() {
            assert!(a.in_point >= 1.0 - 1e-9);
            for b in &shots[i + 1..] {
                let apart = a.in_point + a.duration <= b.in_point + 1e-9
                    || b.in_point + b.duration <= a.in_point + 1e-9;
                assert!(a.src != b.src || apart, "{a:?} overlaps {b:?}");
            }
        }
        let short = run(30.0, &[4.0, 3.0], &BeatCutOptions::default());
        assert!(short.repeats > 0);
        for c in clips(&short) {
            let len = if c.src.as_deref() == Some("s0.mp4") {
                4.0
            } else {
                3.0
            };
            assert!(c.in_point + c.duration <= len + 1e-9, "{c:?}");
        }
    }

    #[test]
    fn a_still_takes_turns_once_the_video_runs_out() {
        // A 3 s video and a logo: the logo must not fill the rest.
        let cut = run(30.0, &[3.0, f64::INFINITY], &BeatCutOptions::default());
        let shots = clips(&cut);
        let logo: Vec<bool> = shots
            .iter()
            .map(|c| c.src.as_deref() == Some("s1.mp4"))
            .collect();
        assert!(logo.len() > 20, "{} shots", logo.len());
        assert!(logo.windows(2).all(|w| !(w[0] && w[1])), "{logo:?}");
        let shown = logo.iter().filter(|l| **l).count();
        assert!(shown >= 2 && shown * 2 <= logo.len(), "{logo:?}");
        // Every shot past the first showing of each piece is a repeat.
        let mut pieces: Vec<(Option<String>, i64)> = shots
            .iter()
            .map(|c| (c.src.clone(), (c.in_point * 1000.0).round() as i64))
            .collect();
        pieces.sort();
        pieces.dedup();
        assert!(cut.repeats > 0);
        assert_eq!(cut.repeats, shots.len() - pieces.len());
    }

    #[test]
    fn a_file_given_twice_counts_once() {
        let dir = tempfile::tempdir().unwrap();
        for f in ["a.mp4", "b.mp4"] {
            std::fs::write(dir.path().join(f), b"").unwrap();
        }
        let full = dir.path().join("a.mp4").to_string_lossy().to_string();
        let given = ["a.mp4", "./a.mp4", "b.mp4", full.as_str(), "b.mp4"].map(String::from);
        assert_eq!(unique(dir.path(), &given), ["a.mp4", "b.mp4"]);
    }

    #[test]
    fn sources_are_muted_unless_kept() {
        let cut = run(30.0, &[1000.0], &BeatCutOptions::default());
        assert!(clips(&cut).iter().all(|c| c.muted));
        let o = BeatCutOptions {
            keep_audio: true,
            ..Default::default()
        };
        let cut = run(30.0, &[1000.0], &o);
        assert!(clips(&cut).iter().all(|c| !c.muted));
    }

    #[test]
    fn bad_options_say_what_to_change() {
        let p = Project::with_size(1080, 1920, 30.0);
        let src = ["a.mp4".to_string()];
        let o = BeatCutOptions {
            offset: 500,
            ..Default::default()
        };
        let e = plan(&p, &src, &[100.0], &song(), &o).unwrap_err();
        assert!(e.to_string().contains("use an offset below 63"), "{e}");
        let o = BeatCutOptions {
            pattern: vec![2, 0],
            ..Default::default()
        };
        let e = plan(&p, &src, &[100.0], &song(), &o).unwrap_err();
        assert!(e.to_string().contains("1 or more"), "{e}");
    }
}
