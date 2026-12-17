use std::collections::HashSet;
use std::ops::RangeInclusive;

use schemars::JsonSchema;
use serde::Serialize;

use crate::model::{ClipKind, Project, TrackKind};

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
    for m in loudness_issues(s) {
        err(None, m);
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

/// Loudness targets exports accept, in LUFS (0 turns mastering off).
pub const LOUDNESS_RANGE: RangeInclusive<f64> = -40.0..=-5.0;
/// True-peak ceilings loudness exports accept, in dBTP.
pub const TRUE_PEAK_RANGE: RangeInclusive<f64> = -9.0..=0.0;

/// Checks a loudness target in LUFS; the error names the valid values.
pub fn check_loudness(lufs: f64) -> anyhow::Result<()> {
    anyhow::ensure!(
        lufs == 0.0 || LOUDNESS_RANGE.contains(&lufs),
        "loudness {lufs} is out of range: use -40 to -5 LUFS (-10.5 for social video, -14 for YouTube) or 0 to turn it off"
    );
    Ok(())
}

/// Checks a true-peak ceiling in dBTP; the error names the valid values.
pub fn check_true_peak(db: f64) -> anyhow::Result<()> {
    anyhow::ensure!(
        TRUE_PEAK_RANGE.contains(&db),
        "true_peak {db} is out of range: use -9 to 0 dBTP (default -1.5)"
    );
    Ok(())
}

/// Loudness settings a hand-edited project may hold that `set_settings`
/// would refuse; an export must not master to them.
fn loudness_issues(s: &crate::model::Settings) -> Vec<String> {
    let loudness = s.loudness.map_or(Ok(()), check_loudness);
    [loudness, check_true_peak(s.true_peak)]
        .into_iter()
        .filter_map(|r| r.err().map(|e| format!("settings.{e}")))
        .collect()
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
    use crate::model::Clip;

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
    fn loudness_settings_out_of_range_are_errors() {
        let mut p = Project::default();
        assert!(validate(&p).is_empty());
        // A hand-edited file: the ceiling would let audio over full scale.
        p.settings.loudness = Some(3.0);
        p.settings.true_peak = 4.0;
        let issues = validate(&p);
        let msg: Vec<&str> = issues.iter().map(|i| i.message.as_str()).collect();
        assert_eq!(msg.len(), 2, "{msg:?}");
        assert!(issues.iter().all(|i| i.level == Level::Error));
        assert!(msg[0].starts_with("settings.loudness 3 ") && msg[0].contains("-40 to -5 LUFS"));
        assert!(msg[1].starts_with("settings.true_peak 4 ") && msg[1].contains("-9 to 0 dBTP"));
        // 0 means off; NaN is never a level.
        p.settings.loudness = Some(0.0);
        p.settings.true_peak = f64::NAN;
        let issues = validate(&p);
        assert_eq!(issues.len(), 1, "{issues:?}");
        assert!(issues[0].message.contains("true_peak NaN"), "{issues:?}");
        p.settings.loudness = Some(f64::NAN);
        p.settings.true_peak = -1.0;
        assert_eq!(validate(&p).len(), 1);
        p.settings.loudness = Some(-14.0);
        assert!(validate(&p).is_empty());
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
