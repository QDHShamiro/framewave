use std::collections::BTreeMap;
use std::fmt::Write;

use crate::model::{ClipKind, Marker, Project, Transform};

/// Tool-written labels with more markers than this (a beat grid) are
/// counted in the summary instead of listed.
const LISTED: usize = 8;

/// Short text view of the timeline: one line per clip. Uses far fewer
/// tokens than the JSON, so AI agents read this first.
pub fn summary(p: &Project) -> String {
    let s = &p.settings;
    let mut out = String::new();
    let clips: usize = p.tracks.iter().map(|t| t.clips.len()).sum();
    let _ = writeln!(
        out,
        "{}x{} @{}fps, {:.2}s, {} tracks, {} clips",
        s.width,
        s.height,
        trim_num(s.fps),
        p.duration(),
        p.tracks.len(),
        clips
    );
    for t in p.tracks.iter().rev() {
        let mut flags = String::new();
        if t.muted {
            flags.push_str(" muted");
        }
        if t.hidden {
            flags.push_str(" hidden");
        }
        let kind = format!("{:?}", t.kind).to_lowercase();
        let _ = writeln!(out, "{} ({kind}{flags}):", t.id);
        for c in &t.clips {
            let what = match c.kind() {
                ClipKind::Media => c.src.clone().unwrap_or_default(),
                ClipKind::Text => format!(
                    "text \"{}\"",
                    c.text.as_ref().map(|x| x.content.as_str()).unwrap_or("")
                ),
                ClipKind::Color => format!("color {}", c.color.clone().unwrap_or_default()),
                ClipKind::Shape => format!(
                    "shape {}",
                    c.shape.as_ref().map(|s| s.kind.name()).unwrap_or("")
                ),
                ClipKind::Adjust => "adjustment".into(),
            };
            let _ = write!(out, "  {} {:.2}-{:.2} {}", c.id, c.start, c.end(), what);
            if c.in_point != 0.0 {
                let _ = write!(out, " in={:.2}", c.in_point);
            }
            if c.speed.is_animated() {
                out.push_str(" speed=ramp");
            } else if !c.speed.is_const(1.0) {
                let _ = write!(out, " speed={}", trim_num(c.speed.at(0.0)));
            }
            if c.muted {
                out.push_str(" muted");
            }
            if !c.transform.is_default() {
                out.push_str(" transformed");
                out.push_str(&camera_note(&c.transform));
            }
            if !c.effects.is_empty() {
                let names: Vec<&str> = c.effects.iter().map(|e| e.plugin.as_str()).collect();
                let _ = write!(out, " fx=[{}]", names.join(","));
            }
            if let Some(tr) = &c.transition {
                let _ = write!(out, " transition={}({}s)", tr.plugin, trim_num(tr.duration));
            }
            out.push('\n');
        }
    }
    if !p.markers.is_empty() {
        let _ = writeln!(out, "markers: {}", marker_list(p));
    }
    out
}

/// ` anchor=x,y` and ` shake=..` when they differ from the defaults.
fn camera_note(tr: &Transform) -> String {
    let mut out = String::new();
    if !tr.anchor_x.is_const(0.5) || !tr.anchor_y.is_const(0.5) {
        if tr.anchor_x.is_animated() || tr.anchor_y.is_animated() {
            out.push_str(" anchor=keys");
        } else {
            let (x, y) = (tr.anchor_x.at(0.0), tr.anchor_y.at(0.0));
            let _ = write!(out, " anchor={},{}", trim_num(x), trim_num(y));
        }
    }
    if tr.shake.is_animated() {
        let _ = write!(out, " shake=keys(peak {})", trim_num(tr.shake.max_value()));
    } else if !tr.shake.is_const(0.0) {
        let _ = write!(out, " shake={}", trim_num(tr.shake.at(0.0)));
    }
    out
}

/// All markers on one line. Labels a tool wrote more than [`LISTED`]
/// times, like the beat grid of `beats --mark`, show as counts.
fn marker_list(p: &Project) -> String {
    let mut counts: BTreeMap<&str, usize> = BTreeMap::new();
    for m in p.markers.iter().filter(|m| m.auto) {
        *counts.entry(m.label.as_str()).or_default() += 1;
    }
    let counted = |m: &Marker| m.auto && counts[m.label.as_str()] > LISTED;
    let mut parts: Vec<String> = p
        .markers
        .iter()
        .filter(|m| !counted(m))
        .map(|m| format!("{:.2} {}", m.t, m.label))
        .collect();
    let grid: Vec<String> = counts
        .iter()
        .filter(|(_, n)| **n > LISTED)
        .map(|(label, n)| format!("{n} {label}"))
        .collect();
    if !grid.is_empty() {
        parts.push(format!("auto: {}", grid.join(", ")));
    }
    parts.join(" | ")
}

fn trim_num(v: f64) -> String {
    let s = format!("{v:.3}");
    s.trim_end_matches('0').trim_end_matches('.').to_string()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{Anim, Clip};

    #[test]
    fn shows_anchor_and_shake() {
        let mut p = Project::default();
        let mut c = Clip::media("a.mp4", 0.0, 2.0);
        c.id = "c1".into();
        c.transform.anchor_x = Anim::Const(1.0);
        c.transform.shake.set_key(0.5, 0.015, crate::Ease::Out);
        c.transform.shake.set_key(0.85, 0.0, crate::Ease::Linear);
        p.tracks[0].clips.push(c);
        let s = summary(&p);
        assert!(s.contains("anchor=1,0.5 shake=keys(peak 0.015)"), "{s}");
    }

    #[test]
    fn a_beat_grid_is_counted_not_listed() {
        let mut p = Project::default();
        let mark = |t: f64, label: &str, auto: bool| Marker {
            t,
            label: label.into(),
            auto,
        };
        for i in 0..40 {
            let label = if i % 4 == 0 { "downbeat" } else { "beat" };
            p.markers.push(mark(i as f64 * 0.5, label, true));
        }
        p.markers.push(mark(8.0, "drop", true));
        p.markers.push(mark(8.0, "drop", false));
        p.markers.push(mark(9.0, "mine", false));
        p.markers.sort_by(|a, b| a.t.total_cmp(&b.t));
        let s = summary(&p);
        let line = s.lines().find(|l| l.starts_with("markers:")).unwrap();
        assert_eq!(
            line,
            "markers: 8.00 drop | 8.00 drop | 9.00 mine | auto: 30 beat, 10 downbeat"
        );
    }
}
