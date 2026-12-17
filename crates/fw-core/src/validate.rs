use std::collections::HashSet;

use schemars::JsonSchema;
use serde::Serialize;

use crate::anim::Anim;
use crate::model::{Clip, ClipKind, Project, TrackKind};

#[derive(Debug, Clone, Serialize, JsonSchema, PartialEq)]
pub struct Issue {
    /// `error` stops a render, `warning` does not.
    pub level: Level,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub clip: Option<String>,
    pub message: String,
}

#[derive(Debug, Clone, Copy, Serialize, JsonSchema, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum Level {
    Error,
    Warning,
}

/// Checks a project without touching any files. Messages are written so an
/// AI agent can fix the problem from the text alone.
pub fn validate(p: &Project) -> Vec<Issue> {
    let mut out = Vec::new();
    let mut err = |clip: Option<&str>, m: String| {
        out.push(Issue {
            level: Level::Error,
            clip: clip.map(Into::into),
            message: m,
        })
    };
    let s = &p.settings;
    if s.width < 16 || s.height < 16 || s.width > 8192 || s.height > 8192 {
        err(
            None,
            format!(
                "canvas {}x{} must be between 16 and 8192 pixels",
                s.width, s.height
            ),
        );
    }
    if s.width % 2 == 1 || s.height % 2 == 1 {
        err(None, "canvas width and height must be even".into());
    }
    if !(s.fps > 0.0 && s.fps <= 240.0) {
        err(None, format!("fps {} must be between 0 and 240", s.fps));
    }
    if parse_color(&s.background).is_none() {
        err(
            None,
            format!("background {} is not a #rrggbb colour", s.background),
        );
    }
    let mut ids = HashSet::new();
    let mut track_ids = HashSet::new();
    for t in &p.tracks {
        if !track_ids.insert(t.id.as_str()) {
            err(None, format!("track id {} is used twice", t.id));
        }
        for c in &t.clips {
            let cid = Some(c.id.as_str());
            if c.id.is_empty() {
                err(None, format!("a clip on track {} has no id", t.id));
            } else if !ids.insert(c.id.as_str()) {
                err(cid, format!("clip id {} is used twice", c.id));
            }
            if !c.duration.is_finite() || c.duration <= 0.0 {
                err(
                    cid,
                    format!("clip {} has duration {} (must be > 0)", c.id, c.duration),
                );
            }
            if c.start < 0.0 {
                err(cid, format!("clip {} starts before 0", c.id));
            }
            let sources = [
                c.src.is_some(),
                c.text.is_some(),
                c.color.is_some(),
                c.adjust,
            ]
            .iter()
            .filter(|b| **b)
            .count();
            if sources != 1 {
                err(
                    cid,
                    format!(
                        "clip {} needs exactly one of src, text, color or adjust (has {sources})",
                        c.id
                    ),
                );
            }
            if t.kind == TrackKind::Audio && c.kind() != ClipKind::Media {
                err(
                    cid,
                    format!(
                        "clip {} is on audio track {} but is not a media file",
                        c.id, t.id
                    ),
                );
            }
            if let Some(col) = &c.color
                && parse_color(col).is_none()
            {
                err(
                    cid,
                    format!("clip {} colour {col} is not #rrggbb or #rrggbbaa", c.id),
                );
            }
            if c.speed.max_value() <= 0.0 && !c.speed.is_animated() {
                err(cid, format!("clip {} speed must be > 0", c.id));
            }
            for m in transform_problems(c) {
                err(cid, m);
            }
        }
    }
    for t in &p.tracks {
        for w in t.clips.windows(2) {
            if w[1].start < w[0].end() - 1e-4 {
                out.push(Issue {
                    level: Level::Warning,
                    clip: Some(w[1].id.clone()),
                    message: format!(
                        "clips {} and {} overlap on track {} ({:.3}s); the later one is drawn on top",
                        w[0].id,
                        w[1].id,
                        t.id,
                        w[0].end() - w[1].start
                    ),
                });
            }
        }
    }
    out
}

/// Anchor and shake values the renderer cannot use, as fix-it messages.
fn transform_problems(c: &Clip) -> Vec<String> {
    let tr = &c.transform;
    let speed = Anim::Const(tr.shake_speed);
    let tilt = Anim::Const(tr.shake_rotation);
    let checks = [
        (
            "anchor_x",
            &tr.anchor_x,
            -1.0,
            2.0,
            "0..1 spans the picture",
        ),
        (
            "anchor_y",
            &tr.anchor_y,
            -1.0,
            2.0,
            "0..1 spans the picture",
        ),
        ("shake", &tr.shake, 0.0, 0.2, "0.015 is a clean hit"),
        ("shake_speed", &speed, 0.0, 60.0, "wobbles per second"),
        ("shake_rotation", &tilt, 0.0, 20.0, "degrees"),
    ];
    checks
        .into_iter()
        .filter_map(|(name, a, lo, hi, hint)| {
            let v = outside(a, lo, hi)?;
            Some(format!(
                "clip {} transform.{name} is {v}; use a number from {lo} to {hi} ({hint})",
                c.id
            ))
        })
        .collect()
}

/// The first value of `a` that is not a finite number in `lo..=hi`.
fn outside(a: &Anim, lo: f64, hi: f64) -> Option<f64> {
    let bad = |v: f64| !(v.is_finite() && (lo..=hi).contains(&v));
    match a {
        Anim::Const(v) => bad(*v).then_some(*v),
        Anim::Keys(keys) => keys.iter().map(|k| k.v).find(|&v| bad(v)),
    }
}

/// `#rgb`, `#rrggbb` or `#rrggbbaa` to straight RGBA in 0..1.
pub fn parse_color(s: &str) -> Option<[f32; 4]> {
    let h = s.strip_prefix('#')?;
    let byte = |i: usize| {
        u8::from_str_radix(h.get(i..i + 2)?, 16)
            .ok()
            .map(|b| b as f32 / 255.0)
    };
    match h.len() {
        3 => {
            let n = |i: usize| {
                u8::from_str_radix(&h[i..i + 1], 16)
                    .ok()
                    .map(|b| (b * 17) as f32 / 255.0)
            };
            Some([n(0)?, n(1)?, n(2)?, 1.0])
        }
        6 => Some([byte(0)?, byte(2)?, byte(4)?, 1.0]),
        8 => Some([byte(0)?, byte(2)?, byte(4)?, byte(6)?]),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn finds_problems() {
        let mut p = Project::default();
        let mut c = Clip::media("a.mp4", 0.0, 0.0);
        c.id = "c1".into();
        c.text = Some(crate::model::TextStyle::new("hi"));
        p.tracks[0].clips.push(c);
        let issues = validate(&p);
        assert!(issues.iter().any(|i| i.message.contains("duration")));
        assert!(issues.iter().any(|i| i.message.contains("exactly one")));
    }

    #[test]
    fn anchor_and_shake_must_be_in_range() {
        let mut p = Project::default();
        let mut c = Clip::media("a.mp4", 0.0, 1.0);
        c.id = "c1".into();
        p.tracks[0].clips.push(c.clone());
        assert!(validate(&p).is_empty());
        c.transform.anchor_x = Anim::Const(1.5);
        c.transform.anchor_y = Anim::Const(-0.5);
        p.tracks[0].clips[0] = c.clone();
        assert!(validate(&p).is_empty(), "a bit outside the picture is fine");
        c.transform.anchor_y = Anim::Const(3.0);
        c.transform.shake = Anim::Const(0.5);
        c.transform.shake_speed = -1.0;
        p.tracks[0].clips[0] = c;
        let msgs: Vec<String> = validate(&p).into_iter().map(|i| i.message).collect();
        assert_eq!(msgs.len(), 3, "{msgs:?}");
        assert!(msgs[0].contains("anchor_y is 3; use a number from -1 to 2"));
        assert!(msgs[1].contains("shake is 0.5"));
        assert!(msgs[2].contains("shake_speed is -1"));
    }

    #[test]
    fn colors() {
        assert_eq!(parse_color("#fff"), Some([1.0, 1.0, 1.0, 1.0]));
        assert_eq!(
            parse_color("#00000080").map(|c| (c[3] * 255.0).round()),
            Some(128.0)
        );
        assert!(parse_color("red").is_none());
    }
}
