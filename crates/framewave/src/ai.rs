//! Smart edits: silence cut, transcript and word cuts, captions, beats,
//! beat cuts, auto vertical, looks and the one-shot social edit.

use std::path::{Path, PathBuf};

use anyhow::{Result, anyhow, bail};
use clap::Args;
use fw_ai::beats::{self, Beats};
use fw_ai::captions::CaptionStyle;
use fw_ai::reframe::{Faces, ReframeOptions};
use fw_ai::silence::SilenceOptions;
use fw_ai::social::{BeatCut, BeatCutOptions, Look};
use fw_ai::transcript::{TranscribeOptions, Transcript};
use fw_core::{Applied, Clip, Op, Project, TrackKind};
use schemars::JsonSchema;
use serde::Deserialize;
use serde_json::{Value, json};

use crate::animate::text_motion;
use crate::store::{Doc, media_ref};

/// Find pauses in the timeline audio and cut them out (all tracks, gaps
/// closed). `dry_run` only lists them.
#[derive(Debug, Args, Deserialize, JsonSchema)]
pub struct SilenceArgs {
    /// Project file (`*.fw.json`).
    pub project: PathBuf,
    /// Silence level in dBFS, e.g. -38 (default: measured from the noise floor).
    #[arg(long, allow_hyphen_values = true)]
    pub threshold_db: Option<f64>,
    /// Only cut pauses at least this long (seconds, default 0.45).
    #[arg(long)]
    pub min_silence: Option<f64>,
    /// Keep this much on each side of a pause (seconds, default 0.12).
    #[arg(long)]
    pub pad: Option<f64>,
    /// Only report what would be cut.
    #[arg(long)]
    #[serde(default)]
    pub dry_run: bool,
}

pub fn silence(a: SilenceArgs) -> Result<Value> {
    let mut doc = Doc::open(&a.project)?;
    let d = SilenceOptions::default();
    let o = SilenceOptions {
        threshold_db: a.threshold_db,
        min_silence: a.min_silence.unwrap_or(d.min_silence),
        pad: a.pad.unwrap_or(d.pad),
    };
    cut_silence(&mut doc, &o, a.dry_run)
}

fn cut_silence(doc: &mut Doc, o: &SilenceOptions, dry_run: bool) -> Result<Value> {
    let audio = fw_ai::timeline_audio(&doc.project, &doc.base, 16_000)?;
    let r = fw_ai::silence::detect(&audio, 16_000, o);
    let mut v = json!({
        "threshold_db": fw_ai::round(r.threshold_db),
        "pauses": r.ranges.len(),
        "removed": fw_ai::round(r.removed),
        "ranges": r.ranges,
    });
    if !dry_run && !r.ranges.is_empty() {
        let applied = doc.cut(&r.ranges, "silence")?;
        v["duration"] = json!(fw_ai::round(doc.project.duration()));
        v["changed"] = json!(applied.changed.len() + applied.removed.len());
    }
    Ok(v)
}

/// Speech to text with word times (whisper, offline). Saves the transcript
/// with the project and returns it numbered for `cut-words`.
#[derive(Debug, Args, Deserialize, JsonSchema)]
pub struct TranscribeArgs {
    /// Project file (`*.fw.json`).
    pub project: PathBuf,
    /// tiny, base, small, medium, large-v3 or turbo (default small).
    #[arg(long)]
    pub model: Option<String>,
    /// Language code like `en` or `de` (default: detect).
    #[arg(long)]
    pub language: Option<String>,
}

pub fn transcribe(a: TranscribeArgs) -> Result<Value> {
    let doc = Doc::open(&a.project)?;
    let t = run_whisper(&doc, a.model, a.language)?;
    Ok(json!({ "language": t.language, "words": t.words.len(), "text": t.numbered() }))
}

fn run_whisper(doc: &Doc, model: Option<String>, language: Option<String>) -> Result<Transcript> {
    if !fw_ai::transcript::whisper_available() {
        bail!(
            "whisper not found: install openai-whisper or whisper.cpp, or set FRAMEWAVE_WHISPER to the command"
        );
    }
    let d = TranscribeOptions::default();
    let o = TranscribeOptions {
        model: model.unwrap_or(d.model),
        language: language.unwrap_or_default(),
    };
    let t = fw_ai::transcript::transcribe(&doc.project, &doc.base, &o)?;
    doc.save_transcript(&t)?;
    Ok(t)
}

/// Show the saved transcript. Numbered (`[time] #index word`) for picking
/// words to cut, or plain text.
#[derive(Debug, Args, Deserialize, JsonSchema)]
pub struct TranscriptArgs {
    /// Project file (`*.fw.json`).
    pub project: PathBuf,
    /// Plain text without word numbers.
    #[arg(long)]
    #[serde(default)]
    pub plain: bool,
}

pub fn transcript(a: TranscriptArgs) -> Result<Value> {
    let t = Doc::open(&a.project)?.transcript()?;
    Ok(Value::String(if a.plain { t.text() } else { t.numbered() }))
}

/// Edit by text: cut words out of the video by their transcript numbers,
/// by phrase, and/or all filler words (um, uh, äh, stutters).
#[derive(Debug, Args, Deserialize, JsonSchema)]
pub struct CutWordsArgs {
    /// Project file (`*.fw.json`).
    pub project: PathBuf,
    /// Word numbers from the transcript: `12`, `15-18`.
    #[arg(long, num_args = 1..)]
    #[serde(default)]
    pub words: Vec<String>,
    /// Cut every place where this exact phrase is said.
    #[arg(long, num_args = 1..)]
    #[serde(default)]
    pub phrase: Vec<String>,
    /// Also cut filler words.
    #[arg(long)]
    #[serde(default)]
    pub fillers: bool,
    /// Only report which words would be cut.
    #[arg(long)]
    #[serde(default)]
    pub dry_run: bool,
}

pub fn cut_words(a: CutWordsArgs) -> Result<Value> {
    let mut doc = Doc::open(&a.project)?;
    let t = doc.transcript()?;
    let mut idx = Vec::new();
    for spec in &a.words {
        for part in spec.split(',').map(str::trim).filter(|s| !s.is_empty()) {
            let (s, e) = part.split_once('-').unwrap_or((part, part));
            let (s, e): (usize, usize) = (
                s.trim().trim_start_matches('#').parse()?,
                e.trim().trim_start_matches('#').parse()?,
            );
            if e < s || e >= t.words.len() {
                bail!("word range {part} is outside 0..{}", t.words.len());
            }
            idx.extend(s..=e);
        }
    }
    for p in &a.phrase {
        let found = t.find(p);
        if found.is_empty() {
            bail!("phrase '{p}' not found in the transcript");
        }
        idx.extend(found.into_iter().flatten());
    }
    if a.fillers {
        idx.extend(t.fillers(&[]));
    }
    idx.sort_unstable();
    idx.dedup();
    if idx.is_empty() {
        return Ok(json!({ "ok": true, "removed_words": [], "note": "nothing to cut" }));
    }
    let ranges = t.ranges(&idx);
    let words: Vec<String> = idx.iter().map(|&i| t.words[i].text.clone()).collect();
    let removed: f64 = ranges.iter().map(|(a, b)| b - a).sum();
    let mut v =
        json!({ "removed_words": words, "ranges": ranges, "removed": fw_ai::round(removed) });
    if !a.dry_run {
        doc.cut(&ranges, "cut words")?;
        v["duration"] = json!(fw_ai::round(doc.project.duration()));
    }
    Ok(v)
}

/// Burn-in captions from the transcript: short word groups, bold font,
/// outline, pop-in. Replaces earlier captions. Run `transcribe` first.
#[derive(Debug, Args, Deserialize, JsonSchema)]
pub struct CaptionsArgs {
    /// Project file (`*.fw.json`).
    pub project: PathBuf,
    /// Words per caption (default 3).
    #[arg(long)]
    pub max_words: Option<usize>,
    /// Characters per caption (default 18).
    #[arg(long)]
    pub max_chars: Option<usize>,
    /// Font: `Anton`, `Archivo Black` or a .ttf/.otf path.
    #[arg(long)]
    pub font: Option<String>,
    /// Text height in pixels (default: by canvas size).
    #[arg(long)]
    pub size: Option<f64>,
    /// Text colour `#rrggbb`.
    #[arg(long)]
    pub color: Option<String>,
    /// Outline colour `#rrggbb`.
    #[arg(long)]
    pub outline: Option<String>,
    /// Box behind the words, `#rrggbbaa`.
    #[arg(long)]
    pub background: Option<String>,
    /// Pixels from the canvas centre (positive = lower).
    #[arg(long, allow_hyphen_values = true)]
    pub y: Option<f64>,
    /// Keep the original letter case.
    #[arg(long)]
    #[serde(default)]
    pub no_uppercase: bool,
    /// No pop-in animation.
    #[arg(long)]
    #[serde(default)]
    pub no_pop: bool,
    /// Animate words in sync with the speech: karaoke, highlight, pop,
    /// words, rise, typewriter, blur_in, reveal, wave, glitch or bounce.
    #[arg(long)]
    #[serde(default)]
    pub words: Option<String>,
    /// Colour of the spoken word for karaoke / highlight (default yellow).
    #[arg(long)]
    #[serde(default)]
    pub highlight: Option<String>,
}

pub fn captions(a: CaptionsArgs) -> Result<Value> {
    let mut doc = Doc::open(&a.project)?;
    let t = doc.transcript()?;
    let d = CaptionStyle::default();
    let style = CaptionStyle {
        max_words: a.max_words.unwrap_or(d.max_words),
        max_chars: a.max_chars.unwrap_or(d.max_chars),
        font: a.font.unwrap_or(d.font),
        size: a.size.unwrap_or(d.size),
        color: a.color.unwrap_or(d.color),
        outline: a.outline.unwrap_or(d.outline),
        uppercase: !a.no_uppercase,
        pop: !a.no_pop,
        y: a.y.or(d.y),
        background: a.background.or(d.background),
        words: match a.words.as_deref() {
            Some(w) => text_motion(w)?,
            None => None,
        },
        highlight: a.highlight,
    };
    let applied = add_captions(&mut doc, &t, &style)?;
    Ok(doc.report(&applied))
}

const CAPTION_TRACK: &str = "captions";

fn add_captions(doc: &mut Doc, t: &Transcript, style: &CaptionStyle) -> Result<Applied> {
    if t.words.is_empty() {
        bail!("the transcript has no words");
    }
    doc.with("captions", |ed, _| {
        let mut p = ed.project().clone();
        p.tracks
            .retain(|tr| tr.name.as_deref() != Some(CAPTION_TRACK));
        let ops = fw_ai::captions::caption_ops(&p, &t.words, style);
        ed.replace(p);
        let applied = ed.edit(&ops)?;
        let mut p = ed.project().clone();
        if let Some(Op::AddTrack { id: Some(id), .. }) = ops.first()
            && let Some(tr) = p.track_mut(id)
        {
            tr.name = Some(CAPTION_TRACK.into());
        }
        ed.replace(p);
        Ok(applied)
    })
}

/// Tempo, beats, bar starts (downbeats), drops, onsets and sections (calm,
/// build, drop, outro) of a music file or of the project's timeline audio.
/// Use the times for cuts and effects; --mark writes them as markers.
#[derive(Debug, Args, Deserialize, JsonSchema)]
pub struct BeatsArgs {
    /// Audio/video file, or a project file for its timeline audio.
    pub source: PathBuf,
    /// List every beat and onset (default: the first 64 of each).
    #[arg(long)]
    #[serde(default)]
    pub all: bool,
    /// Write markers into the project: `beat` or `downbeat` on each beat,
    /// `drop` on drops, `section:<kind>` on section starts, all with
    /// `auto: true`. Replaces the markers an earlier --mark wrote and keeps
    /// all others, also your own `drop` or `beat` markers.
    #[arg(long)]
    #[serde(default)]
    pub mark: bool,
    /// Project to mark when the source is a music file.
    #[arg(long)]
    pub into: Option<PathBuf>,
    /// Timeline time in seconds where the music starts (for --mark).
    #[arg(long)]
    pub offset: Option<f64>,
}

pub fn beats(a: BeatsArgs) -> Result<Value> {
    let target = mark_target(&a)?;
    let b = if is_project(&a.source) {
        let doc = Doc::open(&a.source)?;
        timeline_beats(&doc)?
    } else {
        file_beats(&a.source)?
    };
    let mut v = beats_json(&b, a.all);
    if let Some(path) = target {
        v["marked"] = crate::markers::mark_beats(&path, &b, a.offset.unwrap_or(0.0))?;
    }
    Ok(v)
}

/// The project --mark writes into, once the flags are known to fit.
fn mark_target(a: &BeatsArgs) -> Result<Option<PathBuf>> {
    if let Some(o) = a.offset.filter(|o| !o.is_finite()) {
        bail!("--offset must be a number of seconds, got {o}");
    }
    if !a.mark {
        if a.into.is_some() || a.offset.is_some() {
            bail!("--into and --offset only work with --mark; add --mark to write markers");
        }
        return Ok(None);
    }
    match (&a.into, is_project(&a.source)) {
        (None, true) => Ok(Some(a.source.clone())),
        (Some(p), false) if is_project(p) => Ok(Some(p.clone())),
        (Some(p), false) => bail!(
            "--into must be a project file (*.fw.json), got {}",
            p.display()
        ),
        (None, false) => bail!(
            "--mark needs a project: give a project file as the source, or add --into PROJECT.fw.json to mark the music of {}",
            a.source.display()
        ),
        (Some(_), true) => bail!(
            "--into is for music files; the markers go into the source project {}, so leave out --into",
            a.source.display()
        ),
    }
}

/// Beats as JSON; beats and onsets list the first 64 unless `all`.
fn beats_json(b: &Beats, all: bool) -> Value {
    let first = |v: &[f64]| -> Vec<f64> {
        let n = if all { v.len() } else { v.len().min(64) };
        v[..n].to_vec()
    };
    json!({
        "bpm": fw_ai::round(b.bpm),
        "count": b.beats.len(),
        "beats": first(&b.beats),
        "bars": b.bars().len(),
        "downbeats": b.downbeats,
        "drops": b.drops,
        "drop_db": b.drop_db,
        "drop_confident": b.confident(),
        "sections": b.sections,
        "onsets": first(&b.onsets),
    })
}

/// Puts `clip` on the first empty audio track, or on a new one.
fn audio_track_ops(p: &Project, clip: Clip) -> Vec<Op> {
    match p
        .tracks
        .iter()
        .find(|t| t.kind == TrackKind::Audio && t.clips.is_empty())
    {
        Some(t) => vec![Op::AddClip {
            track: t.id.clone(),
            clip,
        }],
        None => {
            let id = p.next_track_id(TrackKind::Audio);
            vec![
                Op::AddTrack {
                    kind: TrackKind::Audio,
                    id: Some(id.clone()),
                    index: None,
                },
                Op::AddClip { track: id, clip },
            ]
        }
    }
}

fn is_project(p: &Path) -> bool {
    p.to_string_lossy().ends_with(".fw.json")
}

fn file_beats(path: &Path) -> Result<Beats> {
    Ok(beats::analyze(&fw_ai::file_audio(path, beats::RATE)?))
}

fn timeline_beats(doc: &Doc) -> Result<Beats> {
    Ok(beats::analyze(&fw_ai::timeline_audio(
        &doc.project,
        &doc.base,
        beats::RATE,
    )?))
}

#[derive(Debug, Clone, Copy, clap::ValueEnum, Deserialize, JsonSchema)]
#[serde(rename_all = "lowercase")]
pub enum LookArg {
    /// Cuts on the beat, small zoom punches, soft grade, a light shake on drops.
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

impl From<LookArg> for Look {
    fn from(l: LookArg) -> Look {
        match l {
            LookArg::Clean => Look::Clean,
            LookArg::Full => Look::Full,
            LookArg::Velocity => Look::Velocity,
            LookArg::Montage => Look::Montage,
            LookArg::Cine => Look::Cine,
        }
    }
}

/// Music video / montage in one step: puts the music on an audio track and
/// cuts the videos to its beat on whole frames, never late. With a clear
/// drop, builds and drops are cut twice as fast and every drop and section
/// start gets a cut. Each shot shows footage not shown before; only when
/// all of it is used do shots repeat (`repeats` counts them). The videos
/// are muted unless --keep-audio.
#[derive(Debug, Args, Deserialize, JsonSchema)]
pub struct BeatcutArgs {
    /// Project file (`*.fw.json`).
    pub project: PathBuf,
    /// Music file.
    #[arg(long)]
    pub music: PathBuf,
    /// Videos or images to cut between. An image is one shot of footage; a
    /// file given twice counts once.
    #[arg(long, required = true, num_args = 1..)]
    pub sources: Vec<PathBuf>,
    /// Cut every n beats (default 2).
    #[arg(long)]
    pub every: Option<usize>,
    /// Shot lengths in beats, used in turn, e.g. `2,2,1,1`; replaces --every.
    #[arg(long)]
    pub pattern: Option<String>,
    /// Start cutting this many beats after the first beat (or bar).
    #[arg(long)]
    pub offset: Option<usize>,
    /// Start on the first bar start (downbeat).
    #[arg(long)]
    #[serde(default)]
    pub downbeats: bool,
    /// One cut speed for the whole song: no faster cuts in builds and drops.
    #[arg(long)]
    #[serde(default)]
    pub no_sections: bool,
    /// Cut this many frames before each beat (default 0).
    #[arg(long)]
    pub early: Option<u32>,
    /// Keep the sound of the videos (default: muted).
    #[arg(long)]
    #[serde(default)]
    pub keep_audio: bool,
    /// Skip this many seconds at the start of each video.
    #[arg(long)]
    pub skip: Option<f64>,
    /// Stop after this many seconds (default: end of the music's beats).
    #[arg(long)]
    pub length: Option<f64>,
    /// Also add a look on the beat.
    #[arg(long)]
    pub look: Option<LookArg>,
}

pub fn beatcut(a: BeatcutArgs) -> Result<Value> {
    let mut doc = Doc::open(&a.project)?;
    let b = file_beats(&a.music)?;
    if b.beats.len() < 2 {
        bail!("no beat found in {}", a.music.display());
    }
    let info = fw_media::probe(&a.music)?;
    let end = a
        .length
        .unwrap_or(*b.beats.last().unwrap_or(&info.duration))
        .min(info.duration);
    let sources: Vec<String> = a.sources.iter().map(|s| media_ref(&doc.base, s)).collect();
    let music = media_ref(&doc.base, &a.music);
    let o = BeatCutOptions {
        every: a.every.unwrap_or(2).max(1),
        pattern: a
            .pattern
            .as_deref()
            .map(parse_pattern)
            .transpose()?
            .unwrap_or_default(),
        offset: a.offset.unwrap_or(0),
        downbeats: a.downbeats,
        sections: !a.no_sections,
        early: a.early.unwrap_or(0),
        keep_audio: a.keep_audio,
        from: 0.0,
        to: Some(end),
        skip: a.skip.unwrap_or(0.0),
    };
    let mut cut = BeatCut::default();
    let applied = doc.with("beatcut", |ed, base| {
        cut = fw_ai::social::beatcut_ops(ed.project(), base, &sources, &b, &o)?;
        let mut ops = std::mem::take(&mut cut.ops);
        let mut clip = Clip::media(music, 0.0, fw_ai::round(end));
        clip.fade_out = 0.5_f64.min(end / 4.0);
        ops.extend(audio_track_ops(ed.project(), clip));
        let mut applied = ed.edit(&ops)?;
        if let Some(l) = a.look {
            let more = ed.edit(&fw_ai::social::look_ops(ed.project(), &b, l.into())?)?;
            applied.changed.extend(more.changed);
        }
        Ok(applied)
    })?;
    let mut r = doc.report(&applied);
    r["bpm"] = json!(fw_ai::round(b.bpm));
    r["cuts"] = json!(
        cut.cuts
            .iter()
            .map(|&t| fw_ai::round(t))
            .collect::<Vec<_>>()
    );
    r["pattern"] = json!(cut.pattern);
    r["sections"] = json!(cut.sections);
    r["repeats"] = json!(cut.repeats);
    r["early"] = json!(o.early);
    Ok(r)
}

/// `2,2,1,1` to shot lengths in beats.
fn parse_pattern(s: &str) -> Result<Vec<usize>> {
    s.split(',')
        .map(|x| {
            x.trim().parse::<usize>().ok().filter(|n| *n > 0).ok_or_else(|| {
                anyhow!(
                    "bad --pattern '{s}': use beat counts of 1 or more separated by commas, e.g. 2,2,1,1"
                )
            })
        })
        .collect()
}

/// Auto vertical (or any size): sets the canvas size, makes each video
/// cover it and pans it to keep the subject in the crop. Shots with a face
/// aim at the main face and keep it whole, with headroom (face model from
/// `setup face`); other shots follow motion and detail. The report says per
/// clip how often a face was found.
#[derive(Debug, Args, Deserialize, JsonSchema)]
pub struct ReframeArgs {
    /// Project file (`*.fw.json`).
    pub project: PathBuf,
    /// Target width (default 1080).
    #[arg(long)]
    pub width: Option<u32>,
    /// Target height (default 1920).
    #[arg(long)]
    pub height: Option<u32>,
    /// Aim at faces: `auto` (when the face model is installed), `on` (fail
    /// without it) or `off` (motion and detail only).
    #[arg(long, value_enum, default_value = "auto")]
    #[serde(default)]
    pub faces: FacesArg,
}

#[derive(Debug, Clone, Copy, Default, clap::ValueEnum, Deserialize, JsonSchema)]
#[serde(rename_all = "lowercase")]
pub enum FacesArg {
    /// Aim at faces when the face model is installed.
    #[default]
    Auto,
    /// Aim at faces; fail when the face model is missing.
    On,
    /// Motion and detail only.
    Off,
}

impl From<FacesArg> for Faces {
    fn from(f: FacesArg) -> Faces {
        match f {
            FacesArg::Auto => Faces::Auto,
            FacesArg::On => Faces::On,
            FacesArg::Off => Faces::Off,
        }
    }
}

pub fn reframe(a: ReframeArgs) -> Result<Value> {
    let mut doc = Doc::open(&a.project)?;
    let d = ReframeOptions::default();
    let o = ReframeOptions {
        width: a.width.unwrap_or(d.width),
        height: a.height.unwrap_or(d.height),
        faces: a.faces.into(),
        ..d
    };
    let plan = fw_ai::reframe::plan(&doc.project, &doc.base, &o)?;
    let applied = doc.edit(&plan.ops, "reframe")?;
    let mut r = doc.report(&applied);
    r["faces"] = json!(plan.faces);
    Ok(r)
}

/// Social media look synced to the beat: zoom punches, grade, a camera
/// shake on drops; `full` adds flash cuts and glitch on drops. Beats come
/// from `music` or the timeline audio.
#[derive(Debug, Args, Deserialize, JsonSchema)]
pub struct LookArgs {
    /// Project file (`*.fw.json`).
    pub project: PathBuf,
    #[arg(long, value_enum, default_value = "clean")]
    #[serde(default = "clean")]
    pub style: LookArg,
    /// Take the beat from this file instead of the timeline (time 0 = timeline 0).
    #[arg(long)]
    pub music: Option<PathBuf>,
}

fn clean() -> LookArg {
    LookArg::Clean
}

pub fn look(a: LookArgs) -> Result<Value> {
    let mut doc = Doc::open(&a.project)?;
    let b = match &a.music {
        Some(m) => file_beats(m)?,
        None => timeline_beats(&doc)?,
    };
    let ops = fw_ai::social::look_ops(&doc.project, &b, a.style.into())?;
    let applied = doc.edit(&ops, "look")?;
    let mut r = doc.report(&applied);
    r["bpm"] = json!(fw_ai::round(b.bpm));
    Ok(r)
}

/// Talking video to social clip in one step: auto vertical, cut pauses and
/// filler words, captions, optional background music and look. Each step
/// can be switched off; each one is its own undo step.
#[derive(Debug, Args, Deserialize, JsonSchema)]
pub struct SocialArgs {
    /// Project file (`*.fw.json`).
    pub project: PathBuf,
    /// Keep the current size (default: landscape becomes 1080x1920).
    #[arg(long)]
    #[serde(default)]
    pub no_reframe: bool,
    /// Keep pauses.
    #[arg(long)]
    #[serde(default)]
    pub no_silence: bool,
    /// Keep filler words.
    #[arg(long)]
    #[serde(default)]
    pub no_fillers: bool,
    /// No captions.
    #[arg(long)]
    #[serde(default)]
    pub no_captions: bool,
    /// Background music file (quiet, faded out).
    #[arg(long)]
    pub music: Option<PathBuf>,
    /// Music level, 0 to 1 (default 0.18). It dips 12 dB under speech.
    #[arg(long)]
    pub music_volume: Option<f64>,
    /// Keep the music level steady under speech.
    #[arg(long)]
    #[serde(default)]
    pub no_duck: bool,
    /// Look synced to the music beat.
    #[arg(long)]
    pub look: Option<LookArg>,
    /// Whisper model (default small).
    #[arg(long)]
    pub model: Option<String>,
    /// Spoken language, e.g. `en`, `de`.
    #[arg(long)]
    pub language: Option<String>,
}

pub fn social(a: SocialArgs) -> Result<Value> {
    let music_volume = a.music_volume.unwrap_or(0.18);
    if !(0.0..=1.0).contains(&music_volume) {
        bail!("music_volume {music_volume} is out of range: use 0 to 1 (default 0.18)");
    }
    let mut doc = Doc::open(&a.project)?;
    let mut steps = serde_json::Map::new();
    let s = &doc.project.settings;
    if !a.no_reframe && s.width > s.height {
        let ops = fw_ai::reframe::reframe(&doc.project, &doc.base, &ReframeOptions::default())?;
        doc.edit(&ops, "social: vertical")?;
        steps.insert("reframe".into(), json!("1080x1920, following the action"));
    }
    // Transcribe before cutting: whisper hears the untouched audio better,
    // and every later cut keeps the saved transcript in sync.
    let speech = !a.no_captions || !a.no_fillers;
    let whisper = speech && fw_ai::transcript::whisper_available();
    if whisper {
        run_whisper(&doc, a.model.clone(), a.language.clone())?;
    }
    // Pauses and filler words go in one cut, so no tiny pieces stay between.
    let mut ranges = Vec::new();
    if !a.no_silence {
        let audio = fw_ai::timeline_audio(&doc.project, &doc.base, 16_000)?;
        let r = fw_ai::silence::detect(&audio, 16_000, &SilenceOptions::default());
        steps.insert("pauses".into(), json!(r.ranges.len()));
        ranges.extend(r.ranges);
    }
    if whisper && !a.no_fillers {
        let t = doc.transcript()?;
        let idx = t.fillers(&[]);
        steps.insert("fillers".into(), json!(idx.len()));
        ranges.extend(t.ranges(&idx));
    }
    if !ranges.is_empty() {
        let before = doc.project.duration();
        doc.cut(&ranges, "social: cut pauses and fillers")?;
        steps.insert(
            "removed".into(),
            json!(fw_ai::round(before - doc.project.duration())),
        );
    }
    if whisper {
        if !a.no_captions {
            let t = doc.transcript()?;
            add_captions(&mut doc, &t, &CaptionStyle::default())?;
            steps.insert("captions".into(), json!(t.words.len()));
        }
    } else if speech {
        steps.insert(
            "captions".into(),
            json!("skipped: whisper not found (set FRAMEWAVE_WHISPER)"),
        );
    }
    if let Some(m) = &a.music {
        social_music(&mut doc, &a, m, music_volume, &mut steps)?;
    } else if a.look.is_some() {
        bail!("look needs music (the beat comes from it)");
    }
    let mut r = doc.report(&Applied::default());
    r["steps"] = Value::Object(steps);
    Ok(r)
}

/// Social's music: under the whole edit at `volume` and faded out, then
/// the look synced to its beat, then ducked under the speech (last,
/// because the look's speed curves move the speech).
fn social_music(
    doc: &mut Doc,
    a: &SocialArgs,
    m: &Path,
    volume: f64,
    steps: &mut serde_json::Map<String, Value>,
) -> Result<()> {
    let end = doc.project.duration();
    let src = media_ref(&doc.base, m);
    let added = doc.with("social: music", |ed, _| {
        let mut clip = Clip::media(src, 0.0, fw_ai::round(end));
        clip.volume = fw_core::Anim::Const(volume);
        clip.fade_out = 1.0_f64.min(end / 4.0);
        ed.edit(&audio_track_ops(ed.project(), clip))
    })?;
    steps.insert("music".into(), json!(m.display().to_string()));
    let mut retimed = false;
    if let Some(l) = a.look {
        let b = file_beats(m)?;
        let ops = fw_ai::social::look_ops(&doc.project, &b, l.into())?;
        retimed = ops
            .iter()
            .any(|op| matches!(op, Op::Set { path, .. } if path == "speed"));
        doc.edit(&ops, "social: look")?;
        steps.insert("look".into(), json!({ "bpm": fw_ai::round(b.bpm) }));
    }
    let clip = added
        .created
        .into_iter()
        .find(|id| doc.project.clip(id).is_some());
    if let Some(clip) = clip.filter(|_| !a.no_duck) {
        let step = crate::duck::social_step(doc, &clip, retimed);
        steps.insert("duck".into(), step);
    }
    Ok(())
}
