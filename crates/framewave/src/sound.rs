//! Sound tools: sound effects and the demo song made from code (`sfx`)
//! and loudness metering (`loudness`).

use std::path::{Path, PathBuf};

use anyhow::{Result, anyhow, bail};
use clap::Args;
use fw_core::{Clip, Op, Project, TrackKind};
use fw_media::sfx::{self, Kind, Pan, Params, Spec};
use schemars::JsonSchema;
use serde::Deserialize;
use serde_json::{Value, json};

use crate::store::{Doc, media_ref};

/// Folder next to the project for generated sounds.
const SFX_DIR: &str = "sfx";

/// Make a sound effect (whoosh, hit, riser, pop, ...) or the demo song
/// `beat` from code and put it on the timeline so its hit (peak, impact,
/// riser end or the song's drop) lands exactly on each `--at` time. A `.wav`
/// target only writes the file. `--list` shows every kind with its defaults.
#[derive(Debug, Args, Deserialize, JsonSchema)]
pub struct SfxArgs {
    /// Project file (`*.fw.json`) or a `.wav` file to write.
    #[serde(default)]
    pub target: Option<PathBuf>,
    /// whoosh, swish, hit, boom, riser, pop, click, glitch, tick, snare,
    /// flash or beat.
    #[serde(default)]
    pub kind: Option<String>,
    /// Timeline seconds where the hit lands, comma separated for several.
    /// Needed for effects; `beat` starts at 0 without it.
    #[arg(long, value_delimiter = ',')]
    #[serde(default)]
    pub at: Vec<f64>,
    /// Length in seconds (each kind's range is in --list).
    #[arg(long)]
    pub dur: Option<f64>,
    /// Peak level in dB, -60 to 0 (each kind's default is in --list).
    #[arg(long, allow_hyphen_values = true)]
    pub gain: Option<f64>,
    /// Pitch shift in semitones, -24 to 24 (beat: -6 to 6).
    #[arg(long, allow_hyphen_values = true)]
    pub pitch: Option<f64>,
    /// Another seed gives another take of the same sound (default 1).
    #[arg(long)]
    pub seed: Option<u64>,
    /// -1 (left) to 1 (right), or `lr` / `rl` to sweep across on the hit.
    #[arg(long, allow_hyphen_values = true)]
    pub pan: Option<String>,
    /// Tempo of the beat song, 60 to 200 (default 124).
    #[arg(long)]
    pub bpm: Option<f64>,
    /// Length of the beat song in bars (default 24).
    #[arg(long)]
    pub bars: Option<u32>,
    /// Bar the beat song drops on, counted from 1 (default 9).
    #[arg(long)]
    pub drop: Option<u32>,
    /// Audio track for the clips (default: the first sound effect track
    /// that is free at that time, else a new one).
    #[arg(long)]
    pub track: Option<String>,
    /// List the kinds with their defaults instead of making a sound.
    #[arg(long)]
    #[serde(default)]
    pub list: bool,
}

pub fn sfx(a: SfxArgs) -> Result<Value> {
    if a.list {
        return Ok(list());
    }
    let (Some(target), Some(kind)) = (&a.target, &a.kind) else {
        bail!(
            "give a target and a sound: `framewave sfx <project.fw.json | out.wav> <kind> --at T`; `framewave sfx --list` shows the kinds"
        );
    };
    let pan = a.pan.as_deref().map(Pan::parse).transpose()?;
    let params = Params {
        dur: a.dur,
        pitch: a.pitch,
        seed: a.seed,
        pan,
        gain: a.gain,
        bpm: a.bpm,
        bars: a.bars,
        drop: a.drop,
    };
    let spec = Spec::new(Kind::parse(kind)?, &params)?;
    if target
        .extension()
        .is_some_and(|e| e.eq_ignore_ascii_case("wav"))
    {
        if !a.at.is_empty() || a.track.is_some() {
            bail!(
                "--at and --track place a sound in a project; a .wav target only writes the file"
            );
        }
        let sound = spec.render();
        sfx::write_wav(target, &sound.samples, sfx::RATE)?;
        return Ok(json!({
            "ok": true,
            "file": target.display().to_string(),
            "kind": spec.kind.name(),
            "duration": fw_ai::round(sound.duration()),
            "hit": fw_ai::round(sound.hit),
        }));
    }
    if !target.to_string_lossy().ends_with(".fw.json") {
        bail!(
            "{} is neither a project (*.fw.json) nor a .wav file",
            target.display()
        );
    }
    let mut doc = Doc::open(target)?;
    place_sfx(&mut doc, &spec, &a.at, a.track.as_deref())
}

/// Every kind with its defaults, for `--list`.
fn list() -> Value {
    let kinds: Vec<Value> = Kind::ALL
        .into_iter()
        .map(|k| {
            let hit = Spec::new(k, &Params::default()).map(|s| fw_ai::round(s.hit()));
            json!({
                "kind": k.name(),
                "about": k.about(),
                "dur": fw_ai::round(k.default_dur()),
                "dur_range": k.dur_range().map(|(lo, hi)| [lo, hi]),
                "gain": k.default_gain(),
                "hit": hit.ok(),
            })
        })
        .collect();
    json!({
        "kinds": kinds,
        "usage": "framewave sfx <project.fw.json | out.wav> <kind> --at T[,T...] [--dur S] [--gain DB] [--pitch ST] [--seed N] [--pan P|lr|rl] [--track ID]",
        "hit": "seconds from the start of the sound to the moment placed on --at: the peak of whoosh and swish, the end of riser, the drop of beat, the attack of the rest",
    })
}

/// Writes the sound next to the project (or reuses the file made earlier
/// with the same parameters) and adds one clip per cue, each starting so
/// that its hit lands on the cue. One undo step.
pub fn place_sfx(doc: &mut Doc, spec: &Spec, at: &[f64], track: Option<&str>) -> Result<Value> {
    let cues = match (at, spec.kind) {
        ([], Kind::Beat) => vec![spec.hit()],
        ([], k) => bail!(
            "--at is missing: give the timeline seconds where the {} should hit, e.g. --at 2.5 or --at 1,4.2",
            k.name()
        ),
        _ => at.to_vec(),
    };
    let (path, reused) = sound_file(&doc.base, spec)?;
    let src = media_ref(&doc.base, &path);
    let mut scratch = doc.project.clone();
    let (mut ops, mut placed) = (Vec::new(), Vec::new());
    for cue in cues {
        let (start, trim) = placement(spec, cue)?;
        let dur = (spec.length() - trim) * 1e6;
        let dur = dur.floor() / 1e6;
        let music = spec.kind == Kind::Beat;
        let (id, new) = pick_track(&scratch, track, (start, start + dur), music)?;
        let mut clip = Clip::media(src.clone(), start, dur);
        clip.in_point = trim;
        clip.name = Some(spec.kind.name().to_string());
        let mut step = Vec::new();
        if new {
            step.push(Op::AddTrack {
                kind: TrackKind::Audio,
                id: Some(id.clone()),
                index: None,
            });
        }
        step.push(Op::AddClip {
            track: id.clone(),
            clip,
        });
        // Applied to a copy as well, so the next cue sees this clip.
        let mut clip_id = None;
        for op in &step {
            clip_id = fw_core::apply(&mut scratch, op)?.created.pop();
        }
        ops.extend(step);
        placed.push(json!({
            "clip": clip_id,
            "track": id,
            "at": fw_ai::round(cue),
            "start": start,
            "in": trim,
        }));
    }
    let applied = doc.edit(&ops, &format!("sfx {}", spec.kind.name()))?;
    let mut r = doc.report(&applied);
    r["files"] = json!([{
        "file": src,
        "reused": reused,
        "duration": fw_ai::round(spec.length()),
        "hit": fw_ai::round(spec.hit()),
    }]);
    r["placed"] = json!(placed);
    Ok(r)
}

/// Where a sound starts on the timeline and how much of its beginning is
/// cut off, so that its hit lands on `cue`. Microsecond precision.
fn placement(spec: &Spec, cue: f64) -> Result<(f64, f64)> {
    if !(cue.is_finite() && cue >= 0.0) {
        bail!("--at {cue} is not a timeline time: use seconds from 0");
    }
    let micro = |v: f64| (v * 1e6).round() / 1e6;
    let lead = spec.hit();
    if spec.length() - (lead - cue).max(0.0) < 0.01 {
        bail!(
            "--at {cue}: the {} hits {:.3}s after it starts, so nothing of it would play; use --at {:.3} or later",
            spec.kind.name(),
            lead,
            lead
        );
    }
    Ok(if cue >= lead {
        (micro(cue - lead), 0.0)
    } else {
        (0.0, micro(lead - cue))
    })
}

/// The sound's file in `<project dir>/sfx/`, made unless it is already
/// there. Returns the path and whether it was reused.
fn sound_file(base: &Path, spec: &Spec) -> Result<(PathBuf, bool)> {
    let path = base.join(SFX_DIR).join(spec.file_name());
    if path.is_file() {
        return Ok((path, true));
    }
    sfx::write_wav(&path, &spec.render().samples, sfx::RATE)?;
    Ok((path, false))
}

/// A sound effect made by `sfx`. The `beat` song counts as music.
pub(crate) fn is_sfx(c: &Clip) -> bool {
    let song = format!("{SFX_DIR}/{}-", Kind::Beat.name());
    c.src
        .as_deref()
        .is_some_and(|s| s.starts_with(&format!("{SFX_DIR}/")) && !s.starts_with(&song))
}

fn overlaps(c: &Clip, start: f64, end: f64) -> bool {
    c.start < end - 1e-6 && c.end() > start + 1e-6
}

/// Track for a sound from `start` to `end`: the one asked for, else the
/// first audio track holding only sound effects (for `music`: an empty one)
/// that is free then, else a new one. Returns its id and whether it still
/// has to be made.
fn pick_track(
    p: &Project,
    asked: Option<&str>,
    (start, end): (f64, f64),
    music: bool,
) -> Result<(String, bool)> {
    let audio = || {
        let ids: Vec<&str> = p
            .tracks
            .iter()
            .filter(|t| t.kind == TrackKind::Audio)
            .map(|t| t.id.as_str())
            .collect();
        if ids.is_empty() {
            "none yet (leave out --track to make one)".to_string()
        } else {
            ids.join(", ")
        }
    };
    if let Some(id) = asked {
        let t = p
            .track(id)
            .ok_or_else(|| anyhow!("--track {id}: no such track; audio tracks: {}", audio()))?;
        if t.kind != TrackKind::Audio {
            bail!(
                "--track {id} is not an audio track; audio tracks: {}",
                audio()
            );
        }
        if let Some(c) = t.clips.iter().find(|c| overlaps(c, start, end)) {
            bail!(
                "--track {id} already has clip {} from {:.3}s to {:.3}s, where the sound needs {:.3}s to {:.3}s; leave out --track to use a free track",
                c.id,
                c.start,
                c.end(),
                start,
                end
            );
        }
        return Ok((id.to_string(), false));
    }
    let free = p.tracks.iter().find(|t| {
        t.kind == TrackKind::Audio
            && t.clips.iter().all(|c| !music && is_sfx(c))
            && !t.clips.iter().any(|c| overlaps(c, start, end))
    });
    Ok(match free {
        Some(t) => (t.id.clone(), false),
        None => (p.next_track_id(TrackKind::Audio), true),
    })
}

/// Measure loudness like a broadcast meter (EBU R128 / BS.1770-4):
/// integrated LUFS, true peak (dBTP) and sample peak of a media file or of
/// a project's mix. Targets: -10.5 LUFS with -1.5 dBTP for social video,
/// -14 LUFS for YouTube; `render --loudness` masters to them.
#[derive(Debug, Args, Deserialize, JsonSchema)]
pub struct LoudnessArgs {
    /// Media file, or a project (`*.fw.json`) to measure its mix as it
    /// exports without a loudness target.
    pub file: PathBuf,
}

pub fn loudness(a: LoudnessArgs) -> Result<Value> {
    if !a.file.to_string_lossy().ends_with(".fw.json") {
        let m = fw_media::measure_file(&a.file)?.rounded();
        let mut v = serde_json::to_value(m)?;
        v["file"] = json!(a.file.display().to_string());
        return Ok(v);
    }
    let doc = Doc::open(&a.file)?;
    let mut mixer = fw_media::Mixer::new(&doc.project, &doc.base)?;
    let mut v = serde_json::to_value(mixer.measure(&|| false)?.rounded())?;
    v["file"] = json!(a.file.display().to_string());
    if let Some(m) = mixer.master {
        v["target_lufs"] = json!(m.lufs);
        v["true_peak_limit"] = json!(m.true_peak);
        v["note"] = json!("measured before mastering; render turns the mix to the target");
    }
    let issues = fw_core::validate(&doc.project);
    if !issues.is_empty() {
        v["issues"] = json!(issues);
    }
    Ok(v)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn spec(kind: &str, dur: f64) -> Spec {
        let p = Params {
            dur: Some(dur),
            ..Params::default()
        };
        Spec::new(Kind::parse(kind).unwrap(), &p).unwrap()
    }

    fn add(p: &mut Project, op: Op) {
        fw_core::apply(p, &op).unwrap();
    }

    fn clip_on(p: &mut Project, track: &str, src: &str, start: f64, dur: f64) {
        let clip = Clip::media(src, start, dur);
        add(
            p,
            Op::AddClip {
                track: track.into(),
                clip,
            },
        );
    }

    #[test]
    fn hits_land_on_the_cue() {
        // A 1 s whoosh peaks 0.55 s in.
        let s = spec("whoosh", 1.0);
        assert_eq!(placement(&s, 2.0).unwrap(), (1.45, 0.0));
        // Too close to 0 to start early: its start is cut off instead.
        assert_eq!(placement(&s, 0.3).unwrap(), (0.0, 0.25));
        // A riser ends on its cue; at 0 nothing of it would be heard.
        let r = spec("riser", 2.0);
        assert_eq!(placement(&r, 5.0).unwrap(), (3.0, 0.0));
        let e = placement(&r, 0.0).unwrap_err().to_string();
        assert!(e.contains("--at 2.000 or later"), "{e}");
        assert!(placement(&s, -1.0).is_err());
        assert!(placement(&s, f64::NAN).is_err());
    }

    #[test]
    fn effects_share_free_effect_tracks() {
        let mut p = Project::default();
        clip_on(&mut p, "a1", "music.mp3", 0.0, 10.0);
        // The music track is never used: a new track is needed.
        let pick = |p: &Project, asked, start, end| pick_track(p, asked, (start, end), false);
        assert_eq!(pick(&p, None, 1.0, 2.0).unwrap(), ("a2".into(), true));
        add(
            &mut p,
            Op::AddTrack {
                kind: TrackKind::Audio,
                id: Some("a2".into()),
                index: None,
            },
        );
        clip_on(&mut p, "a2", "sfx/hit-0000beef.wav", 1.0, 1.0);
        // Free time on the effect track is reused, busy time is not.
        assert_eq!(pick(&p, None, 2.0, 3.0).unwrap(), ("a2".into(), false));
        assert_eq!(pick(&p, None, 1.5, 2.5).unwrap(), ("a3".into(), true));
        // The beat song is music: it gets a track of its own.
        assert_eq!(
            pick_track(&p, None, (2.0, 3.0), true).unwrap(),
            ("a3".into(), true)
        );
        let song = Clip::media("sfx/beat-0000beef.wav", 0.0, 1.0);
        assert!(!is_sfx(&song) && is_sfx(&Clip::media("sfx/hit-1.wav", 0.0, 1.0)));
        // A track asked for must be audio and free.
        let e = pick(&p, Some("a2"), 1.5, 2.5).unwrap_err().to_string();
        assert!(e.contains("already has clip"), "{e}");
        let e = pick(&p, Some("v1"), 0.0, 1.0).unwrap_err().to_string();
        assert!(
            e.contains("not an audio track") && e.contains("a1, a2"),
            "{e}"
        );
        assert!(pick(&p, Some("a9"), 0.0, 1.0).is_err());
        assert_eq!(
            pick(&p, Some("a1"), 11.0, 12.0).unwrap(),
            ("a1".into(), false)
        );
    }

    #[test]
    fn loudness_settings_are_saved_only_when_set() {
        let mut p = Project::default();
        let unset = |s: &Value| s.get("loudness").is_none() && s.get("true_peak").is_none();
        assert!(unset(&serde_json::to_value(&p.settings).unwrap()));
        let mut set = |fields: &str| -> Result<Value> {
            let op = serde_json::from_str(&format!(r#"{{"op":"set_settings",{fields}}}"#))?;
            fw_core::apply(&mut p, &op)?;
            Ok(serde_json::to_value(&p.settings)?)
        };
        let s = set(r#""loudness":-14,"true_peak":-1"#).unwrap();
        assert_eq!(s["loudness"].as_f64(), Some(-14.0));
        assert_eq!(s["true_peak"].as_f64(), Some(-1.0));
        // 0 turns it off; the default ceiling is not written either.
        let s = set(r#""loudness":0,"true_peak":-1.5"#).unwrap();
        assert!(unset(&s), "{s}");
        let e = set(r#""loudness":-3"#).unwrap_err().to_string();
        assert!(e.contains("-40 to -5 LUFS"), "{e}");
        let e = set(r#""true_peak":1"#).unwrap_err().to_string();
        assert!(e.contains("-9 to 0 dBTP"), "{e}");
    }

    #[test]
    fn sound_commands_parse() {
        #[derive(clap::Parser)]
        struct Cli {
            #[command(subcommand)]
            tool: crate::tools::Tool,
        }
        use clap::Parser;
        for line in [
            "fw sfx --list",
            "fw sfx p.fw.json whoosh --at 1,2.5 --pan -0.5",
            "fw sfx p.fw.json hit --pitch -3 --gain -6",
            "fw duck p.fw.json --amount -12 --voice v1,a2",
            "fw duck --voice v1 p.fw.json --threshold -45",
            "fw loudness out.mp4",
            "fw render p.fw.json --loudness -14 --true-peak -1",
        ] {
            let r = Cli::try_parse_from(line.split_whitespace());
            assert!(r.is_ok(), "{line}: {}", r.err().unwrap());
        }
    }
}
