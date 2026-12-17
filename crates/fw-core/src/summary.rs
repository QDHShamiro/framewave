use std::fmt::Write;

use crate::model::{ClipKind, Project, Transform};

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
        let ms: Vec<String> = p
            .markers
            .iter()
            .map(|m| format!("{:.2} {}", m.t, m.label))
            .collect();
        let _ = writeln!(out, "markers: {}", ms.join(" | "));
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
}
