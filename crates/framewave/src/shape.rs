//! `shape`: vector shapes for motion graphics (boxes, circles, lines,
//! stars, polygons, pie slices), drawn sharp at any size on the GPU.

use std::path::PathBuf;

use anyhow::{Result, anyhow, bail};
use clap::Args;
use fw_core::{
    Anim, Clip, ClipKind, Ease, Key, Op, Paint, Project, ShapeKind, ShapeStyle, TrackKind,
};
use schemars::JsonSchema;
use serde::Deserialize;
use serde_json::Value;

use crate::store::Doc;

/// Add a vector shape: rect (round corners with --radius), ellipse
/// (circle), line, star, polygon (triangle, hexagon) or pie. Sharp at any
/// size. Paints are #rrggbb(aa), linear(#a,#b,deg), radial(#a,#b) or none.
/// --draw S draws the outline on over S seconds (trim paths); keyframe
/// shape.trim_end, shape.width and more with the keyframe tool. It goes on
/// the top shape track that is free at that time, or a new track on top.
#[derive(Debug, Args, Deserialize, JsonSchema)]
pub struct ShapeArgs {
    /// Project file (`*.fw.json`).
    pub project: PathBuf,
    /// rect, ellipse, line, star, polygon or pie (also box, square,
    /// circle, oval, triangle, hexagon).
    pub kind: String,
    /// Timeline start in seconds.
    #[arg(long, default_value_t = 0.0)]
    #[serde(default)]
    pub at: f64,
    /// Length in seconds.
    #[arg(long, default_value_t = 3.0)]
    #[serde(default = "three")]
    pub duration: f64,
    /// Video track id; a missing one is created. Default: the top track of
    /// shapes that is free at that time, else a new track on top.
    #[arg(long)]
    pub track: Option<String>,
    /// Box width in pixels (default 400); the length of a line.
    #[arg(long)]
    pub w: Option<f64>,
    /// Box height in pixels (default: the width; a line: its thickness).
    #[arg(long)]
    pub h: Option<f64>,
    /// Corner rounding in pixels (rect, star, polygon).
    #[arg(long)]
    pub radius: Option<f64>,
    /// Fill paint (default #ffffff; `none` for an outline only). A line
    /// without --stroke is drawn with it.
    #[arg(long)]
    pub fill: Option<String>,
    /// Outline paint; adds an outline centred on the edge.
    #[arg(long)]
    pub stroke: Option<String>,
    /// Outline (or line) thickness in pixels; default 8.
    #[arg(long)]
    pub stroke_width: Option<f64>,
    /// Star tips or polygon corners, 3..=64 (default 5; triangle 3,
    /// hexagon 6).
    #[arg(long)]
    pub points: Option<u32>,
    /// Star inner radius as a share of the outer one, 0.05..=1 (default
    /// 0.45).
    #[arg(long)]
    pub inner: Option<f64>,
    /// Dashed outline `ON,OFF` in pixels, e.g. `20,10`.
    #[arg(long)]
    pub dash: Option<String>,
    /// Soft edge in pixels.
    #[arg(long)]
    pub feather: Option<f64>,
    /// Pixels from the canvas centre.
    #[arg(long)]
    pub x: Option<f64>,
    /// Pixels from the canvas centre (positive = lower).
    #[arg(long)]
    pub y: Option<f64>,
    /// Rotation in degrees.
    #[arg(long)]
    pub rotation: Option<f64>,
    /// Draw the outline on over this many seconds from the clip start
    /// (trim_end 0 -> 1 with easy ease); a pie grows its slice.
    #[arg(long)]
    pub draw: Option<f64>,
    /// Clip name shown in the timeline.
    #[arg(long)]
    pub name: Option<String>,
}

fn three() -> f64 {
    3.0
}

pub fn shape(a: ShapeArgs) -> Result<Value> {
    finite(&a)?;
    let style = style(&a)?;
    let label = format!("shape {}", style.kind.name());
    let mut clip = Clip::new(a.at, a.duration);
    clip.shape = Some(style);
    clip.name = a.name.clone();
    let tr = &mut clip.transform;
    for (anim, v) in [
        (&mut tr.x, a.x),
        (&mut tr.y, a.y),
        (&mut tr.rotation, a.rotation),
    ] {
        if let Some(v) = v {
            *anim = Anim::Const(v);
        }
    }
    let mut doc = Doc::open(&a.project)?;
    let applied = doc.with(&label, |ed, _| {
        let ops = place(ed.project(), a.track.as_deref(), clip)?;
        ed.edit(&ops)
    })?;
    Ok(doc.report(&applied))
}

/// Rejects NaN and infinity (the CLI parses `nan` and `inf`): a project
/// file cannot hold them.
fn finite(a: &ShapeArgs) -> Result<()> {
    let nums = [
        ("at", Some(a.at)),
        ("duration", Some(a.duration)),
        ("w", a.w),
        ("h", a.h),
        ("radius", a.radius),
        ("stroke-width", a.stroke_width),
        ("inner", a.inner),
        ("feather", a.feather),
        ("x", a.x),
        ("y", a.y),
        ("rotation", a.rotation),
        ("draw", a.draw),
    ];
    for (name, v) in nums {
        if let Some(v) = v.filter(|v| !v.is_finite()) {
            bail!("--{name} must be a finite number, not {v}");
        }
    }
    Ok(())
}

/// The shape the arguments describe, checked.
fn style(a: &ShapeArgs) -> Result<ShapeStyle> {
    let kind = ShapeKind::parse(&a.kind).ok_or_else(|| {
        anyhow!(
            "unknown shape '{}': use rect, ellipse, line, star, polygon or pie (also box, square, circle, oval, triangle, hexagon)",
            a.kind
        )
    })?;
    let line = kind == ShapeKind::Line;
    // `--stroke none` means no outline.
    let stroke = a
        .stroke
        .clone()
        .filter(|s| !matches!(Paint::check(s), Ok(None)));
    let thick = a
        .stroke_width
        .unwrap_or(if stroke.is_some() || line { 8.0 } else { 0.0 });
    let w = a.w.unwrap_or(400.0);
    let mut s = ShapeStyle::new(kind);
    s.width = Anim::Const(w);
    s.height = Anim::Const(a.h.unwrap_or(if line { thick } else { w }));
    s.radius = Anim::Const(a.radius.unwrap_or(0.0));
    s.stroke = stroke;
    s.stroke_width = Anim::Const(thick);
    s.fill = a.fill.clone().unwrap_or(s.fill);
    s.points = a
        .points
        .unwrap_or(match a.kind.trim().to_ascii_lowercase().as_str() {
            "triangle" => 3,
            "hexagon" => 6,
            _ => s.points,
        });
    s.inner = a.inner.unwrap_or(s.inner);
    s.feather = a.feather.unwrap_or(0.0);
    if let Some(d) = &a.dash {
        s.dash = dash(d)?;
    }
    if let Some(secs) = a.draw {
        s.trim_end = draw_on(&s, secs, a.duration)?;
    }
    let problems = s.problems();
    if !problems.is_empty() {
        bail!("{}", problems.join("; "));
    }
    if let Some(why) = s.shows_nothing() {
        bail!("this {} {why}", s.kind.name());
    }
    Ok(s)
}

/// `"20,10"` -> `[20, 10]`.
fn dash(text: &str) -> Result<Vec<f64>> {
    let nums: Option<Vec<f64>> = text.split(',').map(|n| n.trim().parse().ok()).collect();
    match nums {
        Some(v) if v.len() == 2 => Ok(v),
        _ => bail!("--dash '{text}' should be ON,OFF in pixels, like 20,10"),
    }
}

/// trim_end keys that draw the outline on over `secs` seconds (a pie grows
/// its slice, so it needs no outline).
fn draw_on(s: &ShapeStyle, secs: f64, duration: f64) -> Result<Anim> {
    if secs <= 0.0 {
        bail!("--draw must be a number of seconds above 0, not {secs}");
    }
    if secs > duration + 1e-9 {
        bail!(
            "--draw {secs} is longer than the clip ({duration} s): use a shorter --draw or a longer --duration"
        );
    }
    if let Some(why) = s.outline_hidden().filter(|_| s.kind != ShapeKind::Pie) {
        bail!(
            "--draw draws the outline on, but this {} has none ({why}): add --stroke PAINT with --stroke-width above 0 (and --fill none for an outline only)",
            s.kind.name()
        );
    }
    Ok(Anim::Keys(vec![
        Key {
            t: 0.0,
            v: 0.0,
            ease: Ease::EasyEase,
        },
        Key {
            t: secs,
            v: 1.0,
            ease: Ease::Linear,
        },
    ]))
}

/// Ops that put `clip` on `track` (created when missing) or, by default,
/// on the top video track of shapes that is free then, like titles from
/// the text tool, else on a new track on top.
fn place(p: &Project, track: Option<&str>, clip: Clip) -> Result<Vec<Op>> {
    let free = |t: &&fw_core::Track| {
        t.kind == TrackKind::Video
            && !t.clips.is_empty()
            && t.clips.iter().all(|c| c.kind() == ClipKind::Shape)
            && !t
                .clips
                .iter()
                .any(|c| c.start < clip.end() - 1e-6 && c.end() > clip.start + 1e-6)
    };
    let existing = match track {
        Some(id) => match p.track(id) {
            Some(t) if t.kind != TrackKind::Video => bail!(
                "track {id} is an audio track; shapes go on video tracks (leave out --track to get one)"
            ),
            Some(_) => Some(id.to_string()),
            None => None,
        },
        None => p.tracks.iter().rev().find(free).map(|t| t.id.clone()),
    };
    let mut ops = Vec::new();
    let track = match existing {
        Some(id) => id,
        None => {
            let id = track.map_or_else(|| p.next_track_id(TrackKind::Video), str::to_string);
            ops.push(Op::AddTrack {
                kind: TrackKind::Video,
                id: Some(id.clone()),
                index: None,
            });
            id
        }
    };
    ops.push(Op::AddClip { track, clip });
    Ok(ops)
}

#[cfg(test)]
mod tests {
    use super::{ShapeArgs, shape};
    use crate::tools::call;
    use fw_core::{Project, ShapeKind};
    use serde_json::json;

    #[test]
    fn shapes_get_their_own_tracks_and_draw_on() {
        let dir = tempfile::tempdir().unwrap();
        let p = dir.path().join("s.fw.json");
        call("new", json!({ "project": p })).unwrap();
        let r = call(
            "shape",
            json!({ "project": p, "kind": "circle", "w": 200, "fill": "none",
                    "stroke": "#ffcc00", "draw": 1.0, "name": "ring" }),
        )
        .unwrap();
        assert_eq!(r["ok"], true, "{r}");
        // Overlaps the ring: a new track on top. After it: that top track.
        call("shape", json!({ "project": p, "kind": "triangle" })).unwrap();
        call(
            "shape",
            json!({ "project": p, "kind": "line", "at": 3.0, "dash": "20,10" }),
        )
        .unwrap();
        let proj = Project::load(&p).unwrap();
        let track_of = |id: &str| proj.find_clip(id).map(|(t, _)| proj.tracks[t].id.clone());
        assert_ne!(track_of("c1"), track_of("c2"));
        assert_eq!(track_of("c2"), track_of("c3"));
        let ring = proj.clip("c1").unwrap();
        let s = ring.shape.as_ref().unwrap();
        assert_eq!((s.kind, s.stroke_width.at(0.0)), (ShapeKind::Ellipse, 8.0));
        assert!(s.height.is_const(200.0));
        assert_eq!((s.trim_end.at(0.0), s.trim_end.at(1.0)), (0.0, 1.0));
        assert!(s.trim_end.at(0.5) > 0.4 && s.trim_end.at(0.5) < 0.6);
        assert_eq!(ring.name.as_deref(), Some("ring"));
        let tri = proj.clip("c2").unwrap().shape.clone().unwrap();
        assert_eq!((tri.kind, tri.points), (ShapeKind::Polygon, 3));
        let line = proj.clip("c3").unwrap().shape.clone().unwrap();
        assert!(line.height.is_const(8.0) && line.dash == vec![20.0, 10.0]);
    }

    #[test]
    fn mistakes_come_back_as_advice() {
        let dir = tempfile::tempdir().unwrap();
        let p = dir.path().join("s.fw.json");
        call("new", json!({ "project": p })).unwrap();
        let err = |args: serde_json::Value| {
            let mut a = json!({ "project": p });
            a.as_object_mut()
                .unwrap()
                .extend(args.as_object().unwrap().clone());
            call("shape", a).unwrap_err().to_string()
        };
        assert!(err(json!({ "kind": "blob" })).contains("use rect, ellipse"));
        assert!(err(json!({ "kind": "rect", "fill": "pink" })).contains("not a paint"));
        assert!(err(json!({ "kind": "star", "points": 2 })).contains("3..=64"));
        assert!(err(json!({ "kind": "rect", "dash": "20" })).contains("ON,OFF"));
        assert!(err(json!({ "kind": "rect", "draw": 1.0 })).contains("--stroke"));
        assert!(err(json!({ "kind": "pie", "draw": 5.0 })).contains("longer than the clip"));
        assert!(err(json!({ "kind": "rect", "track": "a1" })).contains("audio track"));
        // Shapes that could never be seen.
        let ring = json!({ "kind": "circle", "fill": "none", "stroke": "#ffffff",
                           "stroke_width": 0, "draw": 1.0 });
        assert!(err(ring).contains("(stroke_width is 0)"));
        assert!(err(json!({ "kind": "rect", "fill": "none" })).contains("shows nothing"));
        assert!(err(json!({ "kind": "line", "stroke_width": 0 })).contains("shows nothing"));
        let proj = Project::load(&p).unwrap();
        assert!(proj.tracks.iter().all(|t| t.clips.is_empty()));
    }

    #[test]
    fn nan_and_infinity_never_reach_the_file() {
        let dir = tempfile::tempdir().unwrap();
        let p = dir.path().join("s.fw.json");
        call("new", json!({ "project": p })).unwrap();
        let rect = || -> ShapeArgs {
            serde_json::from_value(json!({ "project": p, "kind": "rect" })).unwrap()
        };
        // JSON cannot carry these, but the CLI parses `nan` and `inf`.
        let (mut x, mut duration, mut w, mut draw) = (rect(), rect(), rect(), rect());
        x.x = Some(f64::NAN);
        duration.duration = f64::INFINITY;
        w.w = Some(f64::NEG_INFINITY);
        draw.draw = Some(f64::NAN);
        for (flag, a) in [("x", x), ("duration", duration), ("w", w), ("draw", draw)] {
            let e = shape(a).unwrap_err().to_string();
            assert!(e.contains(&format!("--{flag} must be a finite")), "{e}");
        }
        let proj = Project::load(&p).unwrap();
        assert!(proj.tracks.iter().all(|t| t.clips.is_empty()));
    }
}
