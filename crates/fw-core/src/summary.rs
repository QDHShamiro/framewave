use std::fmt::Write;

use crate::model::{ClipKind, Project};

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
        let ms: Vec<String> = p
            .markers
            .iter()
            .map(|m| format!("{:.2} {}", m.t, m.label))
            .collect();
        let _ = writeln!(out, "markers: {}", ms.join(" | "));
    }
    out
}

fn trim_num(v: f64) -> String {
    let s = format!("{v:.3}");
    s.trim_end_matches('0').trim_end_matches('.').to_string()
}
