//! Music that dips under speech (`duck`), with volume keys a person can
//! still edit by hand.

use std::path::PathBuf;

use anyhow::{Result, bail};
use clap::Args;
use fw_ai::silence::SilenceOptions;
use fw_core::{Anim, Ease, Key, Op, Project, Track, TrackKind};
use schemars::JsonSchema;
use serde::Deserialize;
use serde_json::{Value, json};

use crate::sound::is_sfx;
use crate::store::Doc;

/// Turn music down while someone speaks, with volume keys on the music
/// clips: it dips by `--amount` dB under speech, going down `--attack`
/// seconds before and back up `--release` seconds after; pauses shorter
/// than both together stay down. Speech comes from the saved transcript,
/// else from the voice tracks' sound. Running it again replaces the old
/// dips (it rewrites the music's volume keys, keeping its normal level).
#[derive(Debug, Args, Deserialize, JsonSchema)]
pub struct DuckArgs {
    /// Project file (`*.fw.json`).
    pub project: PathBuf,
    /// Music clip or audio track (default: the one audio track that is not
    /// a voice track and not only sound effects).
    #[arg(long)]
    pub music: Option<String>,
    /// Tracks with speech, comma-separated or repeated: `--voice v1,a2`
    /// (default: every other track with media).
    #[arg(long, value_delimiter = ',')]
    #[serde(default)]
    pub voice: Vec<String>,
    /// How far the music goes down under speech in dB, -40 to -1 (default -12).
    #[arg(long, allow_hyphen_values = true)]
    pub amount: Option<f64>,
    /// Seconds the music takes to go down before speech (default 0.15).
    #[arg(long)]
    pub attack: Option<f64>,
    /// Seconds the music takes to come back after speech (default 0.4).
    #[arg(long)]
    pub release: Option<f64>,
    /// Speech level in dBFS on the voice tracks, -90 to -1, e.g. -38
    /// (default: from the noise floor). Uses the sound even when there is
    /// a transcript.
    #[arg(long, allow_hyphen_values = true)]
    pub threshold: Option<f64>,
}

/// Where `duck_music` finds the speech.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Speech {
    /// The saved transcript, else the voice tracks' sound.
    Auto,
    /// The voice tracks' sound, speech being louder than this many dBFS
    /// (`None` = picked from the noise floor). For when the transcript is
    /// out of date, as after speed changes.
    Sound(Option<f64>),
}

/// How music dips under speech.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Duck {
    /// Change under speech in dB (negative).
    pub amount: f64,
    /// Seconds of ramp down before speech.
    pub attack: f64,
    /// Seconds of ramp up after speech.
    pub release: f64,
}

impl Default for Duck {
    fn default() -> Self {
        Duck {
            amount: -12.0,
            attack: 0.15,
            release: 0.4,
        }
    }
}

fn in_range(v: f64, lo: f64, hi: f64, what: &str) -> Result<f64> {
    if (lo..=hi).contains(&v) {
        Ok(v)
    } else {
        bail!("{what} {v} is out of range: use {lo} to {hi}")
    }
}

pub fn duck(a: DuckArgs) -> Result<Value> {
    let d = Duck::default();
    let o = Duck {
        amount: in_range(a.amount.unwrap_or(d.amount), -40.0, -1.0, "--amount (dB)")?,
        attack: in_range(a.attack.unwrap_or(d.attack), 0.01, 2.0, "--attack (s)")?,
        release: in_range(a.release.unwrap_or(d.release), 0.01, 5.0, "--release (s)")?,
    };
    let speech = match a.threshold {
        Some(db) => Speech::Sound(Some(in_range(db, -90.0, -1.0, "--threshold (dBFS)")?)),
        None => Speech::Auto,
    };
    let mut doc = Doc::open(&a.project)?;
    duck_music(&mut doc, &o, a.music.as_deref(), &a.voice, speech)
}

/// Dips the music under speech in one undo step (`duck` and `social`).
/// `music` is a clip or track id and `voice` track ids; empty = find them.
/// Without any speech it fails and leaves the music as it is.
pub fn duck_music(
    doc: &mut Doc,
    o: &Duck,
    music: Option<&str>,
    voice: &[String],
    speech: Speech,
) -> Result<Value> {
    let p = &doc.project;
    if let Some(v) = voice.iter().find(|v| p.track(v).is_none()) {
        bail!(
            "--voice {v}: no such track; tracks: {}",
            describe(p, &p.tracks.iter().collect::<Vec<_>>())
        );
    }
    let music = music_clips(p, music, voice)?;
    let voice = if voice.is_empty() {
        voice_tracks(p, &music)
    } else {
        voice.to_vec()
    };
    let (words, threshold) = match speech {
        Speech::Auto => (doc.transcript().ok().filter(|t| !t.words.is_empty()), None),
        Speech::Sound(db) => (None, db),
    };
    let (speech, from) = match words {
        Some(t) => (
            t.words.iter().map(|w| (w.start, w.end)).collect(),
            "transcript",
        ),
        None => (detect_speech(doc, &voice, &music, threshold)?, "audio"),
    };
    let dips = fw_ai::merge_ranges(speech, o.attack + o.release);
    let mut ops = Vec::new();
    for id in &music {
        let Some(c) = doc.project.clip(id) else {
            continue;
        };
        let v = duck_volume(&dips, (c.start, c.end()), c.volume.max_value(), o);
        if v != c.volume {
            ops.push(Op::Set {
                clip: id.clone(),
                path: "volume".into(),
                value: serde_json::to_value(&v)?,
            });
        }
    }
    let applied = doc.edit(&ops, "duck")?;
    let mut r = doc.report(&applied);
    let round = |(a, b): (f64, f64)| [fw_ai::round(a), fw_ai::round(b)];
    r["music"] = json!(music);
    r["voice"] = json!(voice);
    r["speech_from"] = json!(from);
    r["dips"] = json!(dips.into_iter().map(round).collect::<Vec<_>>());
    Ok(r)
}

/// `social`'s duck step for its music `clip`, as a short report. After
/// speed changes the saved transcript has the old word times, so the
/// speech then comes from the sound.
pub fn social_step(doc: &mut Doc, clip: &str, retimed: bool) -> Value {
    let speech = if retimed {
        Speech::Sound(None)
    } else {
        Speech::Auto
    };
    match duck_music(doc, &Duck::default(), Some(clip), &[], speech) {
        Ok(r) => json!({
            "dips": r["dips"].as_array().map_or(0, Vec::len),
            "speech_from": r["speech_from"],
        }),
        Err(e) => json!(format!("skipped: {e}")),
    }
}

/// Music clip ids: the clip or track asked for, else the clips of the one
/// audio track that is neither a voice track nor only sound effects.
fn music_clips(p: &Project, asked: Option<&str>, voice: &[String]) -> Result<Vec<String>> {
    let media = |t: &Track| -> Vec<String> {
        t.clips
            .iter()
            .filter(|c| c.src.is_some() && !is_sfx(c))
            .map(|c| c.id.clone())
            .collect()
    };
    let candidates: Vec<&Track> = p
        .tracks
        .iter()
        .filter(|t| t.kind == TrackKind::Audio && !voice.contains(&t.id) && !media(t).is_empty())
        .collect();
    if let Some(x) = asked {
        if voice.iter().any(|v| v == x) {
            bail!("--music {x} is also a --voice track; the music cannot duck under itself");
        }
        if let Some(t) = p.track(x) {
            let ids = media(t);
            if ids.is_empty() {
                bail!("--music {x}: track {x} has no media clips to turn down");
            }
            return Ok(ids);
        }
        return match p.clip(x) {
            Some(c) if c.src.is_some() => Ok(vec![x.to_string()]),
            Some(_) => {
                bail!("--music {x}: clip {x} has no sound (text, colour or adjustment clip)")
            }
            None => bail!(
                "--music {x}: no clip or track with that id; audio tracks: {}",
                describe(p, &candidates)
            ),
        };
    }
    match candidates.as_slice() {
        [t] => Ok(media(t)),
        [] => bail!(
            "no music found: put music on an audio track (`framewave add <project> music.mp3`) or pass --music CLIP|TRACK"
        ),
        many => bail!(
            "more than one audio track could be the music: {}; pass --music with one of them (and --voice for the speech tracks)",
            describe(p, many)
        ),
    }
}

/// Tracks that may carry speech: every unmuted track with media clips that
/// are neither music nor sound effects.
fn voice_tracks(p: &Project, music: &[String]) -> Vec<String> {
    p.tracks
        .iter()
        .filter(|t| {
            !t.muted
                && t.clips
                    .iter()
                    .any(|c| c.src.is_some() && !is_sfx(c) && !music.contains(&c.id))
        })
        .map(|t| t.id.clone())
        .collect()
}

/// `A1 (music.mp3), V1 (video, talk.mp4 +2)` for error messages.
fn describe(p: &Project, tracks: &[&Track]) -> String {
    if tracks.is_empty() {
        return format!("none ({} tracks, none with audio media)", p.tracks.len());
    }
    let one = |t: &Track| {
        let mut files = t.clips.iter().filter_map(|c| c.src.as_deref());
        let first = files.next().map(|s| s.rsplit('/').next().unwrap_or(s));
        let more = files.count();
        let kind = if t.kind == TrackKind::Audio {
            ""
        } else {
            "video, "
        };
        match (first, more) {
            (None, _) => format!("{} ({kind}empty)", t.id),
            (Some(f), 0) => format!("{} ({kind}{f})", t.id),
            (Some(f), n) => format!("{} ({kind}{f} +{n})", t.id),
        }
    };
    tracks.iter().map(|t| one(t)).collect::<Vec<_>>().join(", ")
}

/// Speech on the voice tracks (timeline seconds): everything that is not a
/// pause. Fails when nothing there is loud enough to be speech.
fn detect_speech(
    doc: &Doc,
    voice: &[String],
    music: &[String],
    threshold: Option<f64>,
) -> Result<Vec<(f64, f64)>> {
    const RATE: u32 = 16_000;
    if voice.is_empty() {
        bail!(
            "no voice found: no other track has media; pass --voice with the speech tracks (tracks: {})",
            describe(&doc.project, &doc.project.tracks.iter().collect::<Vec<_>>())
        );
    }
    let mut p = doc.project.clone();
    p.tracks.retain(|t| voice.contains(&t.id));
    for t in &mut p.tracks {
        t.clips.retain(|c| !music.contains(&c.id) && !is_sfx(c));
    }
    let audio = fw_ai::timeline_audio(&p, &doc.base, RATE)?;
    let o = SilenceOptions {
        threshold_db: threshold,
        min_silence: 0.25,
        pad: 0.0,
    };
    let r = fw_ai::silence::detect(&audio, RATE, &o);
    let speech = between(&r.ranges, audio.len() as f64 / RATE as f64);
    if speech.is_empty() {
        bail!(
            "no speech found on {}: nothing there is louder than {} dBFS, so the music was left as it is; give `duck` a lower --threshold (dBFS) or --voice with the tracks that hold speech",
            describe(&p, &p.tracks.iter().collect::<Vec<_>>()),
            r.threshold_db
        );
    }
    Ok(speech)
}

/// The parts of `0..total` outside `gaps` (sorted), without bits too short
/// to be words.
fn between(gaps: &[(f64, f64)], total: f64) -> Vec<(f64, f64)> {
    let mut out = Vec::new();
    let mut t = 0.0;
    for &(a, b) in gaps.iter().chain([(total, total)].iter()) {
        if a - t >= 0.05 {
            out.push((t, a));
        }
        t = f64::max(t, b);
    }
    out
}

/// Volume of a clip from `start` to `end` (timeline seconds) that sits at
/// `base` and dips by `o.amount` dB over each part of `dips` (merged, in
/// timeline seconds), ramping down `o.attack` before and up `o.release`
/// after. Keys are relative to the clip start. Every dip keeps its outer
/// keys at `base`, even outside the clip, so running it again finds the
/// same level.
pub fn duck_volume(dips: &[(f64, f64)], (start, end): (f64, f64), base: f64, o: &Duck) -> Anim {
    let low = (base * 10f64.powf(o.amount / 20.0) * 1e5).round() / 1e5;
    let keys: Vec<Key> = dips
        .iter()
        .filter(|&&(a, b)| a - o.attack < end && b + o.release > start)
        .flat_map(|&(a, b)| {
            [
                (a - o.attack, base),
                (a, low),
                (b, low),
                (b + o.release, base),
            ]
        })
        .map(|(t, v)| Key {
            t: fw_ai::round(t - start),
            v,
            ease: Ease::Linear,
        })
        .collect();
    if keys.is_empty() {
        Anim::Const(base)
    } else {
        Anim::Keys(keys)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn duck() -> Duck {
        Duck::default()
    }

    fn keys(a: &Anim) -> Vec<(f64, f64)> {
        match a {
            Anim::Keys(k) => k.iter().map(|k| (k.t, k.v)).collect(),
            Anim::Const(v) => panic!("expected keys, got constant {v}"),
        }
    }

    #[test]
    fn music_dips_under_speech_with_ramps() {
        let low = 0.5 * 10f64.powf(-12.0 / 20.0);
        let v = duck_volume(&[(2.0, 4.0)], (1.0, 10.0), 0.5, &duck());
        let k = keys(&v);
        assert_eq!(k.len(), 4, "{k:?}");
        // Times are relative to the clip start at 1 s.
        assert_eq!(k[0], (0.85, 0.5));
        assert!((k[1].0 - 1.0).abs() < 1e-9 && (k[1].1 - low).abs() < 1e-5);
        assert!((k[2].0 - 3.0).abs() < 1e-9 && (k[2].1 - low).abs() < 1e-5);
        assert_eq!(k[3], (3.4, 0.5));
        // Halfway down the attack ramp and the release ramp.
        let mid = (0.5 + low) / 2.0;
        assert!((v.at(0.925) - mid).abs() < 1e-4);
        assert!((v.at(3.2) - mid).abs() < 1e-4);
        assert_eq!(v.at(0.0), 0.5);
        assert_eq!(v.at(8.0), 0.5);
    }

    #[test]
    fn short_gaps_stay_down() {
        let o = duck();
        // 0.3 s between words is shorter than attack + release (0.55 s).
        let dips = fw_ai::merge_ranges(vec![(1.0, 2.0), (2.3, 3.0), (5.0, 6.0)], 0.55);
        assert_eq!(dips, vec![(1.0, 3.0), (5.0, 6.0)]);
        let v = duck_volume(&dips, (0.0, 8.0), 1.0, &o);
        assert_eq!(keys(&v).len(), 8);
        let low = 10f64.powf(-12.0 / 20.0);
        assert!((v.at(2.15) - low).abs() < 1e-5, "{}", v.at(2.15));
        assert_eq!(v.at(4.0), 1.0);
    }

    #[test]
    fn ducking_twice_keeps_the_level() {
        let o = duck();
        let dips = [(0.0, 1.5), (3.0, 4.0)];
        let once = duck_volume(&dips, (0.0, 5.0), 0.18, &o);
        let twice = duck_volume(&dips, (0.0, 5.0), once.max_value(), &o);
        assert_eq!(once, twice);
        // Speech at the very start: the music starts low.
        assert!(once.at(0.0) < 0.05);
        // No speech under the clip: nothing changes.
        assert_eq!(duck_volume(&dips, (6.0, 9.0), 0.18, &o), Anim::Const(0.18));
    }

    #[test]
    fn voice_takes_one_value_per_flag() {
        use clap::Parser;
        #[derive(Parser)]
        struct Cli {
            #[command(flatten)]
            duck: DuckArgs,
        }
        let parse = |line: &str| Cli::try_parse_from(line.split_whitespace()).map(|c| c.duck);
        // As clap's usage line puts it: the option before the project.
        let d = parse("duck --voice v1 p.fw.json").unwrap();
        assert_eq!(d.project, PathBuf::from("p.fw.json"));
        assert_eq!(d.voice, ["v1"]);
        let d = parse("duck p.fw.json --voice v1,a2 --voice a3").unwrap();
        assert_eq!(d.voice, ["v1", "a2", "a3"]);
    }

    #[test]
    fn impossible_thresholds_are_refused() {
        let args = |db| DuckArgs {
            project: "missing.fw.json".into(),
            music: None,
            voice: Vec::new(),
            amount: None,
            attack: None,
            release: None,
            threshold: Some(db),
        };
        for db in [10.0, 0.0, -95.0, f64::NAN] {
            let e = super::duck(args(db)).unwrap_err().to_string();
            assert!(
                e.contains("--threshold (dBFS)") && e.contains("-90 to -1"),
                "{e}"
            );
        }
        // A real level gets as far as opening the project.
        let e = super::duck(args(-40.0)).unwrap_err().to_string();
        assert!(e.contains("missing.fw.json not found"), "{e}");
    }

    #[test]
    fn speech_is_what_lies_between_pauses() {
        let s = between(&[(0.0, 1.0), (2.5, 3.0), (3.02, 4.0)], 5.0);
        assert_eq!(s, vec![(1.0, 2.5), (4.0, 5.0)]);
        assert_eq!(between(&[], 2.0), vec![(0.0, 2.0)]);
    }
}
