//! Project and timeline commands: new, info, add, text, split, trim, move,
//! delete, cut, set, keyframe, effect, transition, apply, undo, redo.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

use anyhow::{Context, Result, bail};
use clap::Args;
use fw_core::{Anim, Applied, Clip, ClipKind, Ease, Editor, Op, Project, TextStyle, TrackKind};
use schemars::JsonSchema;
use serde::Deserialize;
use serde_json::{Value, json};

use crate::animate::text_motion;
use crate::store::{Doc, base_of, media_ref};
use crate::text_look;
use crate::tools::{Kv, OpList, parse_json, parse_kv, parse_ops};

/// Argument structs for commands that take only the project file. Each
/// gets its own doc line, because that line is the CLI help and the MCP
/// tool description.
macro_rules! project_only {
    ($( $(#[doc = $doc:literal])* $Name:ident; )*) => { $(
        $(#[doc = $doc])*
        #[derive(Debug, Args, Deserialize, JsonSchema)]
        pub struct $Name {
            /// Project file (`*.fw.json`).
            pub project: PathBuf,
        }
    )* };
}

project_only! {
    /// List problems that stop a render (errors) or look wrong (warnings),
    /// like overlapping clips, missing media or unknown plugins.
    ValidateArgs;
    /// Undo the last edit of this project. History is kept on disk, so undo
    /// works across runs and across CLI and MCP.
    UndoArgs;
    /// Redo the last undone edit.
    RedoArgs;
    /// Make 540p edit copies of big (4K+, high fps) files so `frame` and
    /// `sheet` stay fast. Exports always use the original files.
    ProxyArgs;
}

#[derive(Debug, Clone, Copy, clap::ValueEnum, Deserialize, JsonSchema)]
#[serde(rename_all = "lowercase")]
pub enum Preset {
    /// 1920x1080 (YouTube).
    Landscape,
    /// 1080x1920 (TikTok, Reels, Shorts).
    Vertical,
    /// 1080x1080.
    Square,
    /// 1080x1350 (Instagram feed).
    Portrait,
    /// 3840x2160.
    Uhd,
}

impl Preset {
    fn size(self) -> (u32, u32) {
        match self {
            Preset::Landscape => (1920, 1080),
            Preset::Vertical => (1080, 1920),
            Preset::Square => (1080, 1080),
            Preset::Portrait => (1080, 1350),
            Preset::Uhd => (3840, 2160),
        }
    }
}

/// Create a project. With `media`, the files go on the timeline one after
/// another and the canvas takes the size and frame rate of the first video,
/// so phone videos stay vertical.
#[derive(Debug, Args, Deserialize, JsonSchema)]
pub struct NewArgs {
    /// Project file to create, e.g. `edit.fw.json`.
    pub project: PathBuf,
    /// Canvas preset; default = size of the first video, else landscape.
    #[arg(long)]
    pub preset: Option<Preset>,
    /// Canvas width in pixels (overrides the preset).
    #[arg(long)]
    pub width: Option<u32>,
    /// Canvas height in pixels (overrides the preset).
    #[arg(long)]
    pub height: Option<u32>,
    /// Frames per second (default: the first video's, else 30).
    #[arg(long)]
    pub fps: Option<f64>,
    /// Video, image or audio files to put on the timeline in order.
    #[arg(long, num_args = 1..)]
    #[serde(default)]
    pub media: Vec<PathBuf>,
    /// Overwrite an existing project file.
    #[arg(long)]
    #[serde(default)]
    pub force: bool,
}

pub fn new(a: NewArgs) -> Result<Value> {
    if a.project.exists() && !a.force {
        bail!(
            "{} already exists (use force to overwrite)",
            a.project.display()
        );
    }
    let base = base_of(&a.project);
    let first = a
        .media
        .iter()
        .filter(|m| !fw_media::is_image_path(m))
        .find_map(|m| fw_media::probe(m).ok().filter(|i| i.has_video && !i.still));
    let (mut w, mut h) = a
        .preset
        .map(Preset::size)
        .or(first.as_ref().map(|i| (i.width, i.height)))
        .unwrap_or((1920, 1080));
    w = a.width.unwrap_or(w);
    h = a.height.unwrap_or(h);
    let fps = a
        .fps
        .or(first
            .as_ref()
            .map(|i| i.fps)
            .filter(|f| *f >= 10.0 && *f <= 240.0))
        .unwrap_or(30.0);
    let mut ed = Editor::new(Project::with_size(
        even(w),
        even(h),
        (fps * 1000.0).round() / 1000.0,
    ));
    for m in &a.media {
        add_media(&mut ed, &base, m, &AddOpts::default())?;
    }
    let project = ed.into_project();
    if let Some(dir) = a.project.parent().filter(|d| !d.as_os_str().is_empty()) {
        std::fs::create_dir_all(dir)?;
    }
    project.save(&a.project)?;
    let doc = Doc::open(&a.project)?;
    let mut r = doc.report(&Applied::default());
    r["project"] = json!(a.project.display().to_string());
    r["summary"] = json!(fw_core::summary::summary(&doc.project));
    Ok(r)
}

fn even(v: u32) -> u32 {
    (v.max(16) + 1) & !1
}

/// Show the timeline as short text (one line per clip), plus problems.
/// Read this before editing; it costs far fewer tokens than the JSON.
#[derive(Debug, Args, Deserialize, JsonSchema)]
pub struct InfoArgs {
    /// Project file (`*.fw.json`).
    pub project: PathBuf,
    /// Print the full project JSON instead.
    #[arg(long)]
    #[serde(default)]
    pub json: bool,
}

pub fn info(a: InfoArgs) -> Result<Value> {
    let doc = Doc::open(&a.project)?;
    if a.json {
        // The project as saved, plus what is handy to know without math.
        let mut v = serde_json::to_value(&doc.project)?;
        v["duration"] = json!(fw_ai::round(doc.project.duration()));
        v["issues"] = serde_json::to_value(fw_core::validate(&doc.project))?;
        return Ok(v);
    }
    let mut s = fw_core::summary::summary(&doc.project);
    for i in fw_core::validate(&doc.project) {
        let lvl = if i.level == fw_core::Level::Error {
            "ERROR"
        } else {
            "warning"
        };
        s.push_str(&format!("{lvl}: {}\n", i.message));
    }
    Ok(Value::String(s.trim_end().to_string()))
}

/// List problems that stop a render (errors) or look wrong (warnings).
pub fn validate(a: ValidateArgs) -> Result<Value> {
    let doc = Doc::open(&a.project)?;
    let issues = fw_core::validate(&doc.project);
    let ok = !issues.iter().any(|i| i.level == fw_core::Level::Error);
    Ok(json!({ "ok": ok, "issues": issues }))
}

/// Undo the last edit of this project (history is kept on disk).
pub fn undo(a: UndoArgs) -> Result<Value> {
    let mut doc = Doc::open(&a.project)?;
    let label = doc.undo()?;
    Ok(json!({ "ok": true, "undone": label, "duration": fw_ai::round(doc.project.duration()) }))
}

/// Redo the last undone edit.
pub fn redo(a: RedoArgs) -> Result<Value> {
    let mut doc = Doc::open(&a.project)?;
    let label = doc.redo()?;
    Ok(json!({ "ok": true, "redone": label, "duration": fw_ai::round(doc.project.duration()) }))
}

#[derive(Default)]
struct AddOpts {
    track: Option<String>,
    at: Option<f64>,
    from: f64,
    duration: Option<f64>,
    name: Option<String>,
    /// Pixels from the canvas centre.
    x: Option<f64>,
    y: Option<f64>,
    /// 1 = fitted to the canvas.
    scale: Option<f64>,
}

/// Puts one media file on the timeline. Audio-only files go on an audio
/// track, everything else on a video track. Default position: end of track.
fn add_media(ed: &mut Editor, base: &Path, media: &Path, o: &AddOpts) -> Result<Applied> {
    let info =
        fw_media::probe(media).with_context(|| format!("cannot read {}", media.display()))?;
    let kind = if info.has_video {
        TrackKind::Video
    } else {
        TrackKind::Audio
    };
    let mut out = Applied::default();
    let track = match &o.track {
        Some(id) if ed.project().track(id).is_some() => id.clone(),
        Some(id) => {
            merge(
                &mut out,
                ed.edit(&[Op::AddTrack {
                    kind,
                    id: Some(id.clone()),
                    index: None,
                }])?,
            );
            id.clone()
        }
        None => match ed.project().tracks.iter().find(|t| t.kind == kind) {
            Some(t) => t.id.clone(),
            None => {
                let id = ed.project().next_track_id(kind);
                merge(
                    &mut out,
                    ed.edit(&[Op::AddTrack {
                        kind,
                        id: Some(id.clone()),
                        index: None,
                    }])?,
                );
                id
            }
        },
    };
    let end = ed
        .project()
        .track(&track)
        .and_then(|t| t.clips.iter().map(Clip::end).reduce(f64::max))
        .unwrap_or(0.0);
    let length = if info.still {
        3.0
    } else {
        (info.duration - o.from).max(0.0)
    };
    let duration = o.duration.unwrap_or(length);
    if duration <= 0.0 {
        bail!(
            "{} is shorter than the start point {}",
            media.display(),
            o.from
        );
    }
    let mut clip = Clip::media(
        media_ref(base, media),
        o.at.unwrap_or(end),
        fw_ai::round(duration),
    );
    clip.in_point = o.from;
    clip.name = o.name.clone();
    place(&mut clip, o, info.has_video, media)?;
    merge(&mut out, ed.edit(&[Op::AddClip { track, clip }])?);
    Ok(out)
}

/// Puts a new clip at `--x`/`--y` with size `--scale`.
fn place(clip: &mut Clip, o: &AddOpts, has_video: bool, media: &Path) -> Result<()> {
    if [o.x, o.y, o.scale].iter().any(Option::is_some) && !has_video {
        bail!(
            "{} has no picture, so --x, --y and --scale do not apply; leave them out",
            media.display()
        );
    }
    if let Some(v) = [o.x, o.y].into_iter().flatten().find(|v| !v.is_finite()) {
        bail!("position {v} is not allowed; use pixels from the canvas centre, like 200 or -150");
    }
    if let Some(s) = o.scale.filter(|s| !(s.is_finite() && *s > 0.0)) {
        bail!(
            "scale {s} is not allowed; use a number above 0 (1 = fitted to the canvas, 0.5 = half)"
        );
    }
    let t = &mut clip.transform;
    for (anim, v) in [(&mut t.x, o.x), (&mut t.y, o.y), (&mut t.scale, o.scale)] {
        if let Some(v) = v {
            *anim = Anim::Const(v);
        }
    }
    Ok(())
}

fn merge(a: &mut Applied, b: Applied) {
    a.created.extend(b.created);
    a.removed.extend(b.removed);
    a.changed.extend(b.changed);
}

/// Add a video, image or audio file to the timeline. Default: at the end of
/// the first video track (audio files: first audio track).
#[derive(Debug, Args, Deserialize, JsonSchema)]
pub struct AddArgs {
    /// Project file (`*.fw.json`).
    pub project: PathBuf,
    /// Media file.
    pub media: PathBuf,
    /// Track id (`v1`, `a1`, ...); a missing one is created.
    #[arg(long)]
    pub track: Option<String>,
    /// Timeline start in seconds (default: end of the track).
    #[arg(long)]
    pub at: Option<f64>,
    /// Start inside the media file, in seconds.
    #[arg(long)]
    pub from: Option<f64>,
    /// Length on the timeline (default: rest of the file; images 3 s).
    #[arg(long)]
    pub duration: Option<f64>,
    /// Clip label shown in `info`.
    #[arg(long)]
    pub name: Option<String>,
    /// Pixels right of the canvas centre (negative = left).
    #[arg(long)]
    pub x: Option<f64>,
    /// Pixels below the canvas centre (negative = higher).
    #[arg(long)]
    pub y: Option<f64>,
    /// Size: 1 = fitted to the canvas, 0.5 = half.
    #[arg(long)]
    pub scale: Option<f64>,
}

pub fn add(a: AddArgs) -> Result<Value> {
    let mut doc = Doc::open(&a.project)?;
    let o = AddOpts {
        track: a.track,
        at: a.at,
        from: a.from.unwrap_or(0.0),
        duration: a.duration,
        name: a.name,
        x: a.x,
        y: a.y,
        scale: a.scale,
    };
    let label = format!("add {}", a.media.display());
    let applied = doc.with(&label, |ed, base| add_media(ed, base, &a.media, &o))?;
    Ok(doc.report(&applied))
}

/// Add a text clip (titles, hooks, labels), optionally with a gradient
/// fill, drop shadow, glow and letter animation. It goes on the top text
/// track that is free at that time, or a new track on top.
#[derive(Debug, Args, Deserialize, JsonSchema)]
pub struct TextArgs {
    /// Project file (`*.fw.json`).
    pub project: PathBuf,
    /// The text. `\n` starts a new line.
    pub content: String,
    /// Timeline start in seconds.
    #[arg(long, default_value_t = 0.0)]
    #[serde(default)]
    pub at: f64,
    /// Length in seconds.
    #[arg(long, default_value_t = 3.0)]
    #[serde(default = "three")]
    pub duration: f64,
    /// Height in pixels (default: 7% of the canvas height).
    #[arg(long)]
    pub size: Option<f64>,
    /// Font: `Anton`, `Archivo Black` or a .ttf/.otf path.
    #[arg(long)]
    pub font: Option<String>,
    /// Colour `#rrggbb`.
    #[arg(long)]
    pub color: Option<String>,
    /// Outline colour (adds an outline).
    #[arg(long)]
    pub outline: Option<String>,
    /// Box colour behind the text, `#rrggbbaa`.
    #[arg(long)]
    pub background: Option<String>,
    /// Pixels from the canvas centre (y grows downwards).
    #[arg(long)]
    pub x: Option<f64>,
    /// Pixels from the canvas centre (positive = lower).
    #[arg(long)]
    pub y: Option<f64>,
    /// Write the text in capitals.
    #[arg(long)]
    #[serde(default)]
    pub uppercase: bool,
    /// Pop-in animation.
    #[arg(long)]
    #[serde(default)]
    pub pop: bool,
    /// Paint for the letters instead of the colour: `#rrggbb(aa)`,
    /// `linear(#a,#b,deg)` (0 = left to right) or `radial(#a,#b)`.
    #[arg(long)]
    pub fill: Option<String>,
    /// Drop shadow `COLOR,X,Y,BLUR` in pixels like `#000000b3,0,6,12`.
    /// Parts left off keep those values; no value (empty) = that shadow.
    #[arg(long, num_args = 0..=1, default_missing_value = "")]
    #[arg(value_name = "COLOR,X,Y,BLUR")]
    pub shadow: Option<String>,
    /// Glow under the letters `COLOR,RADIUS,STRENGTH` like `#ffffff,24,1`
    /// (strength up to 4 for neon). No value (empty) = that glow.
    #[arg(long, num_args = 0..=1, default_missing_value = "")]
    #[arg(value_name = "COLOR,RADIUS,STRENGTH")]
    pub glow: Option<String>,
    /// Letter animation: typewriter, words, pop, rise, karaoke, highlight,
    /// blur_in, reveal, wave, glitch or bounce.
    #[arg(long)]
    pub motion: Option<String>,
}

fn three() -> f64 {
    3.0
}

/// The look of a new text clip on a `w`×`h` canvas.
fn text_style(a: &TextArgs, (w, h): (f64, f64)) -> Result<TextStyle> {
    let mut style = TextStyle::new(a.content.replace("\\n", "\n"));
    style.size = a.size.unwrap_or((h * 0.07).round());
    style.max_width = (w * 0.88).round();
    style.uppercase = a.uppercase;
    style.background = a.background.clone();
    if let Some(f) = &a.font {
        style.font = f.clone();
    }
    if let Some(c) = &a.color {
        style.color = c.clone();
    }
    if let Some(o) = &a.outline {
        style.outline = Some(o.clone());
        style.outline_width = (style.size * 0.08).round();
    }
    if let Some(v) = &a.fill {
        style.fill = text_look::fill(v)?;
    }
    if let Some(v) = &a.shadow {
        style.shadow = text_look::shadow(v)?;
    }
    if let Some(v) = &a.glow {
        style.glow = text_look::glow(v)?;
    }
    if let Some(v) = &a.motion {
        style.anim = match text_motion(v)? {
            Some(m) => Some(serde_json::from_value(json!({ "style": m }))?),
            None => None,
        };
    }
    Ok(style)
}

pub fn text(a: TextArgs) -> Result<Value> {
    let mut doc = Doc::open(&a.project)?;
    let (w, h) = (
        doc.project.settings.width as f64,
        doc.project.settings.height as f64,
    );
    let mut clip = Clip::new(a.at, a.duration);
    clip.text = Some(text_style(&a, (w, h))?);
    clip.transform.x = Anim::Const(a.x.unwrap_or(0.0));
    clip.transform.y = Anim::Const(a.y.unwrap_or(0.0));
    if a.pop {
        clip.transform.scale = Anim::Keys(vec![
            fw_core::Key {
                t: 0.0,
                v: 0.7,
                ease: Ease::Back,
            },
            fw_core::Key {
                t: 0.15,
                v: 1.0,
                ease: Ease::Linear,
            },
        ]);
    }
    let applied = doc.with("text", |ed, _| {
        let p = ed.project();
        let free = p.tracks.iter().rev().find(|t| {
            t.kind == TrackKind::Video
                && !t.clips.is_empty()
                && t.clips.iter().all(|c| c.kind() == ClipKind::Text)
                && !t
                    .clips
                    .iter()
                    .any(|c| c.start < a.at + a.duration - 1e-6 && c.end() > a.at + 1e-6)
        });
        let mut ops = Vec::new();
        let track = match free {
            Some(t) => t.id.clone(),
            None => {
                let id = p.next_track_id(TrackKind::Video);
                ops.push(Op::AddTrack {
                    kind: TrackKind::Video,
                    id: Some(id.clone()),
                    index: None,
                });
                id
            }
        };
        ops.push(Op::AddClip { track, clip });
        ed.edit(&ops)
    })?;
    Ok(doc.report(&applied))
}

/// Cut clips in two at a time. Without `clip`, every clip there is cut.
#[derive(Debug, Args, Deserialize, JsonSchema)]
pub struct SplitArgs {
    /// Project file (`*.fw.json`).
    pub project: PathBuf,
    /// Timeline time in seconds.
    #[arg(long)]
    pub at: f64,
    /// Only cut this clip (default: every clip under the playhead).
    pub clip: Option<String>,
}

pub fn split(a: SplitArgs) -> Result<Value> {
    let op = match a.clip {
        Some(clip) => Op::Split { clip, at: a.at },
        None => Op::SplitAll { at: a.at },
    };
    run_ops(&a.project, &[op], "split")
}

/// Change where a clip starts or ends on the timeline. The picture stays in
/// place (the source in-point follows).
#[derive(Debug, Args, Deserialize, JsonSchema)]
pub struct TrimArgs {
    /// Project file (`*.fw.json`).
    pub project: PathBuf,
    /// Clip id.
    pub clip: String,
    /// New timeline start in seconds.
    #[arg(long)]
    pub start: Option<f64>,
    /// New timeline end in seconds.
    #[arg(long)]
    pub end: Option<f64>,
}

pub fn trim(a: TrimArgs) -> Result<Value> {
    if a.start.is_none() && a.end.is_none() {
        bail!("give start and/or end");
    }
    run_ops(
        &a.project,
        &[Op::Trim {
            clip: a.clip,
            start: a.start,
            end: a.end,
        }],
        "trim",
    )
}

/// Move a clip to a new start time (and optionally another track).
#[derive(Debug, Args, Deserialize, JsonSchema)]
pub struct MoveArgs {
    /// Project file (`*.fw.json`).
    pub project: PathBuf,
    /// Clip id.
    pub clip: String,
    /// New timeline start in seconds.
    #[arg(long)]
    pub to: f64,
    /// Move to this track id as well.
    #[arg(long)]
    pub track: Option<String>,
}

pub fn move_clip(a: MoveArgs) -> Result<Value> {
    run_ops(
        &a.project,
        &[Op::Move {
            clip: a.clip,
            start: a.to,
            track: a.track,
        }],
        "move",
    )
}

/// Remove clips by id. `ripple` closes the gaps.
#[derive(Debug, Args, Deserialize, JsonSchema)]
pub struct DeleteArgs {
    /// Project file (`*.fw.json`).
    pub project: PathBuf,
    /// Clip ids.
    #[arg(required = true, num_args = 1..)]
    pub clips: Vec<String>,
    /// Close the gaps the deleted clips leave.
    #[arg(long)]
    #[serde(default)]
    pub ripple: bool,
}

pub fn delete(a: DeleteArgs) -> Result<Value> {
    let ops: Vec<Op> = a
        .clips
        .into_iter()
        .map(|clip| Op::Delete {
            clip,
            ripple: a.ripple,
        })
        .collect();
    run_ops(&a.project, &ops, "delete")
}

/// Remove a time range from the timeline (all tracks unless `tracks`) and
/// close the gap. Keeps the transcript in sync.
#[derive(Debug, Args, Deserialize, JsonSchema)]
pub struct CutArgs {
    /// Project file (`*.fw.json`).
    pub project: PathBuf,
    /// Start of the range in seconds.
    #[arg(long)]
    pub from: f64,
    /// End of the range in seconds.
    #[arg(long)]
    pub to: f64,
    /// Only these tracks.
    #[arg(long, num_args = 1..)]
    #[serde(default)]
    pub tracks: Vec<String>,
    /// Leave a gap instead of closing it.
    #[arg(long)]
    #[serde(default)]
    pub keep_gap: bool,
}

pub fn cut(a: CutArgs) -> Result<Value> {
    if a.to <= a.from {
        bail!("to must be after from");
    }
    let mut doc = Doc::open(&a.project)?;
    let applied = if a.tracks.is_empty() && !a.keep_gap {
        doc.cut(&[(a.from, a.to)], "cut")?
    } else {
        let tracks = (!a.tracks.is_empty()).then_some(a.tracks);
        doc.edit(
            &[Op::DeleteRange {
                from: a.from,
                to: a.to,
                tracks,
                ripple: !a.keep_gap,
            }],
            "cut",
        )?
    };
    Ok(doc.report(&applied))
}

/// Set any clip field by dotted path: `transform.scale`, `transform.fit`
/// (contain/cover/stretch/none), `transform.anchor_x`/`anchor_y` (0..1,
/// the point scale and rotation turn around), `transform.shake`,
/// `transform.shake_speed` (Hz), `transform.shake_rotation` (degrees),
/// `speed`, `volume`, `text.content`, `text.color`, `fade_in`, `muted`,
/// `blend`, ...
#[derive(Debug, Args, Deserialize, JsonSchema)]
pub struct SetArgs {
    /// Project file (`*.fw.json`).
    pub project: PathBuf,
    /// Clip id.
    pub clip: String,
    /// Dotted field path.
    pub path: String,
    /// New value as JSON (`1.2`, `"cover"`, `true`); plain text is a string.
    #[arg(value_parser = parse_json)]
    pub value: Value,
}

pub fn set(a: SetArgs) -> Result<Value> {
    run_ops(
        &a.project,
        &[Op::Set {
            clip: a.clip,
            path: a.path,
            value: a.value,
        }],
        "set",
    )
}

/// Add or replace a keyframe on an animatable field (`transform.x`,
/// `transform.y`, `transform.scale`, `transform.rotation`,
/// `transform.opacity`, `transform.anchor_x`, `transform.anchor_y`,
/// `transform.shake`, `speed`, `volume`, `effects.0.<param>`, and on
/// shape clips `shape.width`, `shape.height`, `shape.radius`,
/// `shape.stroke_width`, `shape.trim_start`, `shape.trim_end`,
/// `shape.trim_offset`). The anchor is the point scale and rotation turn
/// around (0..1 across the clip, 0.5 = centre); shake is camera shake as a
/// fraction of the canvas width.
#[derive(Debug, Args, Deserialize, JsonSchema)]
pub struct KeyframeArgs {
    /// Project file (`*.fw.json`).
    pub project: PathBuf,
    /// Clip id.
    pub clip: String,
    /// Field path.
    pub path: String,
    /// Seconds from the clip start.
    #[arg(long)]
    pub t: f64,
    /// Value at that time (not needed with `remove`).
    #[arg(long, required_unless_present = "remove")]
    pub v: Option<f64>,
    /// Curve to the next key: linear, in, out, in_out, hold, back, expo,
    /// bounce, elastic, sine, circ, easy_ease, or your own Bezier
    /// `bezier(x1,y1,x2,y2)` like CSS.
    #[arg(long)]
    pub ease: Option<String>,
    /// Remove the keyframe at `t` instead of setting one.
    #[arg(long)]
    #[serde(default)]
    pub remove: bool,
}

pub fn keyframe(a: KeyframeArgs) -> Result<Value> {
    if a.remove {
        return run_ops(
            &a.project,
            &[Op::RemoveKeyframe {
                clip: a.clip,
                path: a.path,
                t: a.t,
            }],
            "keyframe",
        );
    }
    let v =
        a.v.context("keyframe needs a value (v) unless remove is set")?;
    let ease: Ease = match a.ease {
        Some(e) => Ease::parse(&e).with_context(|| {
            format!("unknown ease '{e}': use a name like out or easy_ease, or bezier(x1,y1,x2,y2)")
        })?,
        None => Ease::default(),
    };
    run_ops(
        &a.project,
        &[Op::Keyframe {
            clip: a.clip,
            path: a.path,
            t: a.t,
            v,
            ease,
        }],
        "keyframe",
    )
}

/// Add an effect plugin to a clip (`framewave plugins` lists them). An
/// effect on an adjustment clip changes everything below it.
#[derive(Debug, Args, Deserialize, JsonSchema)]
pub struct EffectArgs {
    /// Project file (`*.fw.json`).
    pub project: PathBuf,
    /// Clip id.
    pub clip: String,
    /// Plugin id, e.g. `grade`, `blur`, `glow`, `shake`.
    pub plugin: String,
    /// Parameters as `name=value`.
    #[arg(long = "param", value_parser = parse_kv)]
    #[serde(default)]
    #[schemars(with = "Vec<String>")]
    pub params: Vec<Kv>,
}

pub fn effect(a: EffectArgs) -> Result<Value> {
    let params = a
        .params
        .into_iter()
        .map(|Kv(k, v)| (k, Anim::Const(v)))
        .collect();
    run_ops(
        &a.project,
        &[Op::AddEffect {
            clip: a.clip,
            plugin: a.plugin,
            params,
        }],
        "effect",
    )
}

/// Set the transition from the previous clip on the track into this clip,
/// centred on its start (`whip`, `zoom`, `flash`, `wipe`, `fade`, ...).
#[derive(Debug, Args, Deserialize, JsonSchema)]
pub struct TransitionArgs {
    /// Project file (`*.fw.json`).
    pub project: PathBuf,
    /// Id of the clip the transition goes into.
    pub clip: String,
    /// Transition plugin id.
    pub plugin: String,
    /// Length in seconds.
    #[arg(long, default_value_t = 0.4)]
    #[serde(default = "point_four")]
    pub duration: f64,
    /// Parameters as `name=value`.
    #[arg(long = "param", value_parser = parse_kv)]
    #[serde(default)]
    #[schemars(with = "Vec<String>")]
    pub params: Vec<Kv>,
}

fn point_four() -> f64 {
    0.4
}

pub fn transition(a: TransitionArgs) -> Result<Value> {
    let params: BTreeMap<String, f64> = a.params.into_iter().map(|Kv(k, v)| (k, v)).collect();
    let op = Op::SetTransition {
        clip: a.clip,
        plugin: a.plugin,
        duration: a.duration,
        params,
    };
    run_ops(&a.project, &[op], "transition")
}

/// Apply a batch of edit ops in one step (one undo). Op format:
/// `framewave schema ops`. All ops succeed or none are applied.
#[derive(Debug, Args, Deserialize, JsonSchema)]
pub struct ApplyArgs {
    /// Project file (`*.fw.json`).
    pub project: PathBuf,
    /// JSON list of ops, e.g. `[{"op":"split_all","at":2.5}]`. CLI: also
    /// `@ops.json` or `-` for stdin.
    #[arg(value_parser = parse_ops)]
    pub ops: OpList,
}

pub fn apply(a: ApplyArgs) -> Result<Value> {
    run_ops(&a.project, &a.ops.0, "apply")
}

pub(crate) fn run_ops(project: &Path, ops: &[Op], label: &str) -> Result<Value> {
    let mut doc = Doc::open(project)?;
    let applied = doc.edit(ops, label)?;
    Ok(doc.report(&applied))
}
