//! `html`: put an HTML/CSS page on the timeline as a layer (titles, lower
//! thirds, charts, cards). Write the markup inline or point at a file.

use std::path::PathBuf;

use anyhow::{Result, bail};
use clap::Args;
use fw_core::{Clip, Op, TrackKind};
use schemars::JsonSchema;
use serde::Deserialize;
use serde_json::Value;

use crate::store::Doc;

/// Add an HTML/CSS layer drawn by a headless Edge or Chrome on a
/// transparent background at the canvas size. CSS animations play on the
/// timeline frame by frame (define `window.fwSeek(t)` for a JS timeline).
/// Give `code` (a snippet or a whole page, saved to `html/` next to the
/// project) or `file`.
#[derive(Debug, Args, Deserialize, JsonSchema)]
pub struct HtmlArgs {
    /// Project file (`*.fw.json`).
    pub project: PathBuf,
    /// HTML/CSS markup. A snippet gets a page around it with a transparent
    /// background and no margins.
    #[arg(long)]
    #[serde(default)]
    pub code: Option<String>,
    /// An existing `.html` file instead of `code`.
    #[arg(long)]
    #[serde(default)]
    pub file: Option<PathBuf>,
    /// Timeline start in seconds.
    #[arg(long, default_value_t = 0.0)]
    #[serde(default)]
    pub at: f64,
    /// Length in seconds.
    #[arg(long, default_value_t = 4.0)]
    #[serde(default = "four")]
    pub duration: f64,
    /// Clip label shown in `info`.
    #[arg(long)]
    #[serde(default)]
    pub name: Option<String>,
}

fn four() -> f64 {
    4.0
}

/// Whole page around a snippet: transparent, no margins, canvas-sized body.
pub fn page(code: &str) -> String {
    if code.to_ascii_lowercase().contains("<html") {
        return code.to_string();
    }
    format!(
        "<!doctype html>\n<html>\n<head>\n<meta charset=\"utf-8\">\n<style>\nhtml, body {{ margin: 0; width: 100%; height: 100%; background: transparent; overflow: hidden; }}\n</style>\n</head>\n<body>\n{code}\n</body>\n</html>\n"
    )
}

pub fn html(a: HtmlArgs) -> Result<Value> {
    if a.duration <= 0.0 {
        bail!("duration must be above 0");
    }
    let mut doc = Doc::open(&a.project)?;
    let src = match (&a.code, &a.file) {
        (Some(code), None) => {
            let dir = doc.base.join("html");
            std::fs::create_dir_all(&dir)?;
            let n = (1..)
                .find(|n| !dir.join(format!("layer{n}.html")).exists())
                .unwrap_or(1);
            std::fs::write(dir.join(format!("layer{n}.html")), page(code))?;
            format!("html/layer{n}.html")
        }
        (None, Some(f)) => {
            let path = if f.is_absolute() {
                f.clone()
            } else {
                std::env::current_dir()?.join(f)
            };
            if !path.is_file() {
                bail!("{} not found", f.display());
            }
            crate::store::media_ref(&doc.base, &path)
        }
        _ => bail!("give either code or file"),
    };
    let mut clip = Clip::media(src, a.at.max(0.0), a.duration);
    clip.name = a.name.clone();
    let (at, end) = (clip.start, clip.end());
    let applied = doc.with("html", |ed, _| {
        let p = ed.project();
        // Top video track that is free there, so the layer sits above the video.
        let free = p
            .tracks
            .iter()
            .rev()
            .find(|t| t.kind == TrackKind::Video)
            .filter(|t| {
                !t.clips.is_empty()
                    && !t
                        .clips
                        .iter()
                        .any(|c| c.start < end - 1e-6 && c.end() > at + 1e-6)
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn snippets_get_a_transparent_page() {
        let p = page("<h1>Hi</h1>");
        assert!(p.contains("background: transparent") && p.contains("<h1>Hi</h1>"));
        let whole = "<html><body>x</body></html>";
        assert_eq!(page(whole), whole);
    }

    #[test]
    fn code_becomes_a_file_on_a_new_top_track() {
        use crate::tools::call;
        use serde_json::json;
        let dir = tempfile::tempdir().unwrap();
        let p = dir.path().join("h.fw.json");
        call("new", json!({ "project": p })).unwrap();
        call(
            "text",
            json!({ "project": p, "content": "a", "duration": 4.0 }),
        )
        .unwrap();
        call(
            "html",
            json!({ "project": p, "code": "<b>1</b>", "at": 1.0 }),
        )
        .unwrap();
        call(
            "html",
            json!({ "project": p, "code": "<b>2</b>", "at": 5.0 }),
        )
        .unwrap();
        assert!(dir.path().join("html/layer1.html").is_file());
        assert!(dir.path().join("html/layer2.html").is_file());
        let proj = crate::store::Doc::open(&p).unwrap().project;
        let top = proj
            .tracks
            .iter()
            .rev()
            .find(|t| t.kind == TrackKind::Video)
            .unwrap();
        assert_eq!(top.clips.len(), 2, "both layers share the free top track");
        assert!(call("html", json!({ "project": p })).is_err());
        assert!(call("html", json!({ "project": p, "file": "missing.html" })).is_err());
    }
}
