//! Stickers: Lucide icons, Noto emoji and SVG files that pop in on the
//! timeline (`sticker`), and the names to pick from (`stickers`).

use std::hash::{DefaultHasher, Hash, Hasher};
use std::path::{Path, PathBuf};

use anyhow::{Context, Result, bail};
use clap::Args;
use fw_ai::stickers::{Exit, Pop, PopKeys, pop_keys};
use fw_core::{Anim, Applied, Clip, Editor, Op, Settings, TrackKind};
use fw_media::sticker::{Kind, LUCIDE_VERSION, Sticker};
use schemars::JsonSchema;
use serde::Deserialize;
use serde_json::{Value, json};

use crate::store::{Doc, media_ref};

/// Most stickers in one call.
const MAX_STICKERS: usize = 20;

/// Row spacing, in sticker sizes.
const SPACING: f64 = 1.25;

/// Puts stickers on the timeline: Lucide icons, emoji or SVG files that pop
/// in, side by side in a row, each one `stagger` after the one before.
/// Icons are white unless `color` is given; emoji keep their colours. Emoji
/// that are not built in are downloaded once. One undo step.
#[derive(Debug, Args, Deserialize, JsonSchema)]
pub struct StickerArgs {
    /// Project file (`*.fw.json`).
    pub project: PathBuf,
    /// Stickers, comma-separated: Lucide icon names (`heart`), emoji (`🔥`),
    /// emoji names (`fire`, `red heart`) or `.svg` files. `icon:` or
    /// `emoji:` in front picks the kind when a name is both (`emoji:rocket`).
    /// `stickers --search WORD` lists names.
    pub what: String,
    /// Start of the first sticker (s).
    #[arg(long, default_value_t = 0.0)]
    #[serde(default)]
    pub at: f64,
    /// How long each sticker stays (s).
    #[arg(long, default_value_t = 1.5)]
    #[serde(default = "one_and_a_half")]
    pub duration: f64,
    /// Pixels right of the canvas centre (negative = left). A row of
    /// stickers is centred here.
    #[arg(long, default_value_t = 0.0)]
    #[serde(default)]
    pub x: f64,
    /// Pixels below the canvas centre (negative = higher).
    #[arg(long, default_value_t = 0.0)]
    #[serde(default)]
    pub y: f64,
    /// Size as a share of the canvas's shorter side (0.15 = 162 px at 1080p).
    #[arg(long, default_value_t = 0.15)]
    #[serde(default = "small")]
    pub size: f64,
    /// Icon colour, `#RRGGBB` (default white). Emoji keep their colours.
    #[arg(long)]
    pub color: Option<String>,
    /// Icon line width, 0.25 to 8 (Lucide draws with 2).
    #[arg(long)]
    pub stroke: Option<f64>,
    /// How each sticker comes in.
    #[arg(long, value_enum, default_value = "clean")]
    #[serde(default = "clean")]
    pub pop: PopArg,
    /// How each sticker leaves.
    #[arg(long, value_enum, default_value = "cut")]
    #[serde(default = "cut")]
    pub exit: ExitArg,
    /// Seconds from one sticker's start to the next one's.
    #[arg(long, default_value_t = 0.1)]
    #[serde(default = "tenth")]
    pub stagger: f64,
    /// Track name; made on top of all tracks when missing. Stickers that
    /// would overlap in time go on `NAME 2`, `NAME 3`, ...
    #[arg(long, default_value = "Stickers")]
    #[serde(default = "stickers_track")]
    pub track: String,
}

fn one_and_a_half() -> f64 {
    1.5
}

fn small() -> f64 {
    0.15
}

fn tenth() -> f64 {
    0.1
}

fn clean() -> PopArg {
    PopArg::Clean
}

fn cut() -> ExitArg {
    ExitArg::Cut
}

fn stickers_track() -> String {
    "Stickers".into()
}

#[derive(Debug, Clone, Copy, clap::ValueEnum, Deserialize, JsonSchema)]
#[serde(rename_all = "lowercase")]
pub enum PopArg {
    /// Grows to 108 % in 4 frames, settles in 5 more, fades in over 2.
    Clean,
    /// Grows to 118 %, turns in from -12° and rises into place.
    Loud,
    /// Just appears.
    None,
}

impl From<PopArg> for Pop {
    fn from(p: PopArg) -> Pop {
        match p {
            PopArg::Clean => Pop::Clean,
            PopArg::Loud => Pop::Loud,
            PopArg::None => Pop::None,
        }
    }
}

#[derive(Debug, Clone, Copy, clap::ValueEnum, Deserialize, JsonSchema)]
#[serde(rename_all = "lowercase")]
pub enum ExitArg {
    /// Ends on its last frame.
    Cut,
    /// Swells a little, then shrinks away over 5 frames; gone on its last frame.
    Shrink,
}

impl From<ExitArg> for Exit {
    fn from(e: ExitArg) -> Exit {
        match e {
            ExitArg::Cut => Exit::Cut,
            ExitArg::Shrink => Exit::Shrink,
        }
    }
}

/// One sticker, checked and ready for the timeline.
struct Planned {
    sticker: Sticker,
    svg: String,
    file: PathBuf,
    start: f64,
    duration: f64,
    x: f64,
    keys: PopKeys,
    notes: Vec<String>,
}

pub fn sticker(a: StickerArgs) -> Result<Value> {
    let mut doc = Doc::open(&a.project)?;
    let planned = plan(&a, &doc.project.settings, &doc.base.join("stickers"))?;
    for p in &planned {
        save(&p.file, &p.svg)?;
    }
    let mut added = Vec::new();
    let label = format!("sticker {}", a.what);
    let applied = doc.with(&label, |ed, base| {
        let mut out = Applied::default();
        for p in &planned {
            let track = lane(ed, &a.track, (p.start, p.start + p.duration), &mut out)?;
            let src = media_ref(base, &p.file);
            let clip = add_clip(ed, p, &src, &track, &mut out)?;
            added.push(report(p, &clip, &track, &src));
        }
        Ok(out)
    })?;
    let mut v = doc.report(&applied);
    v["stickers"] = json!(added);
    Ok(v)
}

/// Finds, styles, sizes and times every sticker, so nothing is written when
/// one of them is wrong.
fn plan(a: &StickerArgs, s: &Settings, dir: &Path) -> Result<Vec<Planned>> {
    check(a)?;
    let names: Vec<&str> = a
        .what
        .split(',')
        .map(str::trim)
        .filter(|w| !w.is_empty())
        .collect();
    if names.is_empty() {
        bail!("no sticker given; name one or more, comma-separated, like heart,🔥,red heart");
    }
    if names.len() > MAX_STICKERS {
        bail!(
            "{} stickers is too many for one call; use at most {MAX_STICKERS} and call sticker again for more",
            names.len()
        );
    }
    let canvas = (s.width as f64, s.height as f64);
    let side = a.size * canvas.0.min(canvas.1);
    let frames = (a.duration * s.fps).round().max(1.0) as u32;
    let middle = (names.len() - 1) as f64 / 2.0;
    let mut out = Vec::new();
    for (i, what) in names.into_iter().enumerate() {
        let sticker = fw_media::sticker::find(what)?;
        let (svg, mut notes) = sticker.styled(a.color.as_deref(), a.stroke)?;
        let tree = fw_media::svg::parse(svg.as_bytes(), &sticker.label())?;
        let (w, h) = fw_media::svg::nominal_size(&tree);
        let (w, h) = (w as f64, h as f64);
        // The clip is fitted into the canvas first; scale makes its longer
        // side `side` pixels.
        let fit = (canvas.0 / w).min(canvas.1 / h);
        let scale = side / (w.max(h) * fit);
        let x = a.x + (i as f64 - middle) * SPACING * side;
        let half = (w * fit * scale / 2.0, h * fit * scale / 2.0);
        if x.abs() + half.0 > canvas.0 / 2.0 + 0.5 || a.y.abs() + half.1 > canvas.1 / 2.0 + 0.5 {
            notes.push(format!(
                "{} reaches past the canvas edge; move the row with --x/--y or use a smaller --size",
                sticker.label()
            ));
        }
        let keys = pop_keys(
            a.pop.into(),
            a.exit.into(),
            s.fps,
            frames,
            (scale, a.y),
            canvas.1,
        )?;
        let first = ((a.at + i as f64 * a.stagger) * s.fps).round();
        let file = dir.join(format!("{}-{}.svg", slug(&sticker.name), hash8(&svg)));
        out.push(Planned {
            sticker,
            svg,
            file,
            start: first / s.fps,
            duration: frames as f64 / s.fps,
            x,
            keys,
            notes,
        });
    }
    Ok(out)
}

/// Names the first bad number and what it should look like.
fn check(a: &StickerArgs) -> Result<()> {
    let centre = "pixels from the canvas centre, like 200 or -150";
    let checks = [
        (
            "at",
            a.at,
            a.at >= 0.0,
            "seconds from the timeline start, 0 or more",
        ),
        (
            "duration",
            a.duration,
            a.duration > 0.0,
            "seconds above 0, like 1.5",
        ),
        (
            "size",
            a.size,
            a.size > 0.0 && a.size <= 1.0,
            "a share of the canvas's shorter side above 0 and up to 1, like 0.15",
        ),
        (
            "stagger",
            a.stagger,
            a.stagger >= 0.0,
            "seconds between sticker starts, 0 or more, like 0.1",
        ),
        ("x", a.x, true, centre),
        ("y", a.y, true, centre),
    ];
    for (name, v, good, hint) in checks {
        if !(v.is_finite() && good) {
            bail!("{name} {v} is not allowed; use {hint}");
        }
    }
    Ok(())
}

/// File-name part of a sticker name: `red heart` gives `red-heart`.
fn slug(name: &str) -> String {
    let mut s = String::new();
    for c in name.chars().flat_map(char::to_lowercase) {
        if c.is_ascii_alphanumeric() {
            s.push(c);
        } else if !s.ends_with('-') {
            s.push('-');
        }
    }
    let s: String = s.trim_matches('-').chars().take(40).collect();
    match s.trim_end_matches('-') {
        "" => "sticker".into(),
        s => s.into(),
    }
}

/// Short content hash, so a changed sticker gets a new file.
fn hash8(text: &str) -> String {
    let mut h = DefaultHasher::new();
    text.hash(&mut h);
    format!("{:08x}", h.finish() as u32)
}

/// Writes `svg` to `file` unless it is already there.
fn save(file: &Path, svg: &str) -> Result<()> {
    if std::fs::read_to_string(file).is_ok_and(|old| old == svg) {
        return Ok(());
    }
    if let Some(dir) = file.parent() {
        std::fs::create_dir_all(dir).with_context(|| format!("cannot create {}", dir.display()))?;
    }
    std::fs::write(file, svg).with_context(|| format!("cannot write {}", file.display()))
}

/// Track for a sticker shown from `start` to `end`: the first of the tracks
/// `name`, `name 2`, `name 3`, ... that is free then, so stickers never
/// overlap on a track. A missing one is made on top of all tracks.
fn lane(
    ed: &mut Editor,
    name: &str,
    (start, end): (f64, f64),
    out: &mut Applied,
) -> Result<String> {
    let mut n = 1;
    loop {
        let lane = match n {
            1 => name.to_string(),
            _ => format!("{name} {n}"),
        };
        let named = |id: &str, t: Option<&str>| {
            t.is_some_and(|t| t.eq_ignore_ascii_case(&lane)) || (n == 1 && id == name)
        };
        let p = ed.project();
        let Some(t) = p.tracks.iter().find(|t| named(&t.id, t.name.as_deref())) else {
            return add_track(ed, &lane, out);
        };
        if t.kind != TrackKind::Video {
            bail!(
                "track {} ({lane}) is an audio track; stickers need a video track, so pick another --track name",
                t.id
            );
        }
        if t.clips
            .iter()
            .all(|c| c.end() <= start + 1e-4 || c.start >= end - 1e-4)
        {
            return Ok(t.id.clone());
        }
        n += 1;
    }
}

/// Makes a video track called `name` on top of all tracks.
fn add_track(ed: &mut Editor, name: &str, out: &mut Applied) -> Result<String> {
    let id = ed.project().next_track_id(TrackKind::Video);
    let op = Op::AddTrack {
        kind: TrackKind::Video,
        id: Some(id.clone()),
        index: None,
    };
    out.created.extend(ed.edit(&[op])?.created);
    let mut p = ed.project().clone();
    if let Some(t) = p.track_mut(&id) {
        t.name = Some(name.to_string());
    }
    ed.replace(p);
    Ok(id)
}

/// Adds the sticker's clip; returns its id.
fn add_clip(
    ed: &mut Editor,
    p: &Planned,
    src: &str,
    track: &str,
    out: &mut Applied,
) -> Result<String> {
    let mut clip = Clip::media(src, p.start, p.duration);
    clip.name = Some(p.sticker.label());
    let t = &mut clip.transform;
    t.x = Anim::Const(p.x);
    t.y = p.keys.y.clone();
    t.scale = p.keys.scale.clone();
    t.opacity = p.keys.opacity.clone();
    t.rotation = p.keys.rotation.clone();
    let track = track.to_string();
    let created = ed.edit(&[Op::AddClip { track, clip }])?.created;
    let id = created
        .last()
        .cloned()
        .context("the sticker clip was not added")?;
    out.created.extend(created);
    Ok(id)
}

fn report(p: &Planned, clip: &str, track: &str, src: &str) -> Value {
    let mut v = json!({
        "clip": clip,
        "track": track,
        "name": p.sticker.name,
        "kind": p.sticker.kind,
        "start": fw_ai::round(p.start),
        "end": fw_ai::round(p.start + p.duration),
        "file": src,
    });
    if let Some(e) = &p.sticker.emoji {
        v["emoji"] = json!(e);
    }
    if !p.notes.is_empty() {
        v["notes"] = json!(p.notes);
    }
    v
}

/// Lists sticker names, best match first: every Lucide icon and every
/// emoji. Emoji with `built_in: false` are downloaded on first use. Needs
/// no project.
#[derive(Debug, Args, Deserialize, JsonSchema)]
pub struct StickersArgs {
    /// Word to look for, like `heart` or `party` (default: list all).
    #[arg(long)]
    pub search: Option<String>,
    /// Only icons, only emoji, or both.
    #[arg(long, value_enum, default_value = "all")]
    #[serde(default = "all")]
    pub kind: KindArg,
    /// Most names to list.
    #[arg(long, default_value_t = 40)]
    #[serde(default = "forty")]
    pub limit: usize,
}

fn all() -> KindArg {
    KindArg::All
}

fn forty() -> usize {
    40
}

#[derive(Debug, Clone, Copy, clap::ValueEnum, Deserialize, JsonSchema)]
#[serde(rename_all = "lowercase")]
pub enum KindArg {
    /// Lucide line icons: they take --color and --stroke.
    Icon,
    /// Emoji: they keep their own colours.
    Emoji,
    /// Icons and emoji.
    All,
}

pub fn stickers(a: StickersArgs) -> Result<Value> {
    if a.limit == 0 {
        bail!("limit 0 is not allowed; use 1 or more, like 40");
    }
    let kind = match a.kind {
        KindArg::Icon => Some(Kind::Icon),
        KindArg::Emoji => Some(Kind::Emoji),
        KindArg::All => None,
    };
    let word = a.search.as_deref().unwrap_or("");
    let mut hits = fw_media::sticker::search(word, kind, a.limit.saturating_add(1));
    let more = hits.len() > a.limit;
    hits.truncate(a.limit);
    let (icons, emoji, built_in) = fw_media::sticker::counts();
    let mut v = json!({
        "count": hits.len(),
        "stickers": hits,
        "library": {
            "icons": icons,
            "emoji": emoji,
            "built_in_emoji": built_in,
            "sources": format!("Lucide {LUCIDE_VERSION} icons (ISC), Noto Emoji (Apache-2.0)"),
        },
    });
    if hits.is_empty() {
        v["hint"] = json!(format!(
            "no name contains '{word}'; try a shorter or another word, or --kind all"
        ));
    } else if more {
        v["hint"] = json!("more names match; raise --limit or use a longer word");
    }
    Ok(v)
}
