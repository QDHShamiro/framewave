//! Project files on disk: load, save, undo/redo history and the stored
//! transcript. History lives in `<project dir>/.framewave/<name>/`, so every
//! CLI call (and every AI agent) can undo the last edits.

use std::path::{Path, PathBuf};

use anyhow::{Context, Result, bail};
use fw_ai::transcript::Transcript;
use fw_core::{Applied, Editor, Issue, Op, Project};
use serde_json::{Value, json};

const HISTORY: usize = 100;

pub struct Doc {
    pub path: PathBuf,
    /// Folder media paths are relative to.
    pub base: PathBuf,
    pub project: Project,
}

impl Doc {
    pub fn open(path: &Path) -> Result<Doc> {
        if !path.exists() {
            bail!(
                "{} not found; create it with `framewave new {}`",
                path.display(),
                path.display()
            );
        }
        let project = Project::load(path)?;
        Ok(Doc {
            path: path.to_path_buf(),
            base: base_of(path),
            project,
        })
    }

    /// Name without `.fw.json`, used for the state folder.
    fn name(&self) -> String {
        let f = self
            .path
            .file_name()
            .and_then(|f| f.to_str())
            .unwrap_or("project");
        f.trim_end_matches(".json")
            .trim_end_matches(".fw")
            .to_string()
    }

    fn state(&self) -> PathBuf {
        self.base.join(".framewave").join(self.name())
    }

    fn stack(&self, which: &str) -> PathBuf {
        self.state().join(which)
    }

    /// Applies ops, records the old state for undo and saves.
    pub fn edit(&mut self, ops: &[Op], label: &str) -> Result<Applied> {
        self.with(label, |ed, _| ed.edit(ops))
    }

    /// Runs `f` on an editor; saves with one undo step if it succeeds.
    pub fn with(
        &mut self,
        label: &str,
        f: impl FnOnce(&mut Editor, &Path) -> Result<Applied>,
    ) -> Result<Applied> {
        let before = self.project.clone();
        let mut ed = Editor::new(before.clone());
        let applied = f(&mut ed, &self.base)?;
        self.project = ed.into_project();
        self.commit(&before, label)?;
        Ok(applied)
    }

    /// Saves the current project and pushes `before` on the undo stack.
    pub fn commit(&self, before: &Project, label: &str) -> Result<()> {
        // Checked first: a project that cannot be saved leaves no undo step.
        let json = self.project.to_file_json()?;
        if *before != self.project {
            push(&self.stack("undo"), before, label)?;
            let _ = std::fs::remove_dir_all(self.stack("redo"));
        }
        Project::write_file(&self.path, &json)
    }

    pub fn undo(&mut self) -> Result<String> {
        self.step("undo", "redo")
    }

    pub fn redo(&mut self) -> Result<String> {
        self.step("redo", "undo")
    }

    fn step(&mut self, from: &str, to: &str) -> Result<String> {
        let Some((file, label, project)) = pop(&self.stack(from))? else {
            bail!("nothing to {from}");
        };
        push(&self.stack(to), &self.project, &label)?;
        self.project = project;
        self.project.save(&self.path)?;
        std::fs::remove_file(file)?;
        Ok(label)
    }

    fn transcript_path(&self) -> PathBuf {
        self.state().join("transcript.json")
    }

    pub fn transcript(&self) -> Result<Transcript> {
        let p = self.transcript_path();
        if !p.exists() {
            bail!(
                "no transcript yet; run `framewave transcribe {}` first",
                self.path.display()
            );
        }
        Transcript::load(&p)
    }

    pub fn save_transcript(&self, t: &Transcript) -> Result<()> {
        let p = self.transcript_path();
        std::fs::create_dir_all(p.parent().context("bad path")?)?;
        std::fs::write(&p, serde_json::to_string(t)?)?;
        Ok(())
    }

    /// Ripple-deletes ranges on all tracks and keeps the transcript in sync.
    pub fn cut(&mut self, ranges: &[(f64, f64)], label: &str) -> Result<Applied> {
        // A piece shorter than this between two cuts looks like a glitch.
        let ranges = fw_ai::merge_ranges(ranges.to_vec(), 0.2);
        let applied = self.edit(&fw_ai::delete_ops(&ranges), label)?;
        if let Ok(mut t) = self.transcript() {
            for &(a, b) in ranges.iter().rev() {
                t.apply_cut(a, b);
            }
            self.save_transcript(&t)?;
        }
        Ok(applied)
    }

    /// Short report after an edit: what changed plus any problems.
    pub fn report(&self, applied: &Applied) -> Value {
        let issues: Vec<Issue> = fw_core::validate(&self.project);
        let clips: usize = self.project.tracks.iter().map(|t| t.clips.len()).sum();
        let mut v = json!({
            "ok": true,
            "duration": fw_ai::round(self.project.duration()),
            "clips": clips,
        });
        for (k, list) in [
            ("created", &applied.created),
            ("removed", &applied.removed),
            ("changed", &applied.changed),
        ] {
            if !list.is_empty() {
                v[k] = json!(dedup(list));
            }
        }
        if !issues.is_empty() {
            v["issues"] = json!(issues);
        }
        v
    }
}

fn dedup(list: &[String]) -> Vec<String> {
    let mut out: Vec<String> = Vec::new();
    for s in list {
        if !out.contains(s) {
            out.push(s.clone());
        }
    }
    out
}

pub fn base_of(path: &Path) -> PathBuf {
    let abs = std::path::absolute(path).unwrap_or_else(|_| path.to_path_buf());
    abs.parent()
        .map(Path::to_path_buf)
        .unwrap_or_else(|| PathBuf::from("."))
}

/// Path to store in the project: relative to the project folder when the
/// file is inside it, else absolute. Always forward slashes.
pub fn media_ref(base: &Path, media: &Path) -> String {
    let abs = std::path::absolute(media).unwrap_or_else(|_| media.to_path_buf());
    let s = match abs.strip_prefix(base) {
        Ok(rel) => rel.to_path_buf(),
        Err(_) => abs,
    };
    s.to_string_lossy().replace('\\', "/")
}

fn entries(dir: &Path) -> Vec<PathBuf> {
    let mut v: Vec<PathBuf> = std::fs::read_dir(dir)
        .map(|r| {
            r.filter_map(|e| e.ok().map(|e| e.path()))
                .filter(|p| p.extension().is_some_and(|e| e == "json"))
                .collect()
        })
        .unwrap_or_default();
    v.sort();
    v
}

fn push(dir: &Path, p: &Project, label: &str) -> Result<()> {
    std::fs::create_dir_all(dir)?;
    let list = entries(dir);
    let next = list
        .last()
        .and_then(|l| l.file_stem()?.to_str()?.parse::<u64>().ok())
        .map_or(1, |n| n + 1);
    let doc = json!({ "label": label, "project": p });
    std::fs::write(
        dir.join(format!("{next:08}.json")),
        serde_json::to_string(&doc)?,
    )?;
    if list.len() + 1 > HISTORY {
        for old in &list[..list.len() + 1 - HISTORY] {
            let _ = std::fs::remove_file(old);
        }
    }
    Ok(())
}

fn pop(dir: &Path) -> Result<Option<(PathBuf, String, Project)>> {
    let Some(last) = entries(dir).pop() else {
        return Ok(None);
    };
    let v: Value = serde_json::from_str(&std::fs::read_to_string(&last)?)?;
    let label = v["label"].as_str().unwrap_or("edit").to_string();
    let project = Project::from_json(&v["project"].to_string())?;
    Ok(Some((last, label, project)))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn undo_redo_roundtrip() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("a.fw.json");
        Project::default().save(&path).unwrap();
        let mut d = Doc::open(&path).unwrap();
        d.edit(
            &[Op::AddMarker {
                t: 1.0,
                label: "x".into(),
            }],
            "marker",
        )
        .unwrap();
        d.edit(
            &[Op::AddMarker {
                t: 2.0,
                label: "y".into(),
            }],
            "marker 2",
        )
        .unwrap();
        assert_eq!(Doc::open(&path).unwrap().project.markers.len(), 2);
        assert_eq!(d.undo().unwrap(), "marker 2");
        assert_eq!(Doc::open(&path).unwrap().project.markers.len(), 1);
        d.undo().unwrap();
        assert!(d.undo().is_err());
        d.redo().unwrap();
        assert_eq!(Doc::open(&path).unwrap().project.markers.len(), 1);
        // A new edit clears redo.
        d.edit(
            &[Op::AddMarker {
                t: 3.0,
                label: "z".into(),
            }],
            "z",
        )
        .unwrap();
        assert!(d.redo().is_err());
    }

    #[test]
    fn edits_that_cannot_be_saved_change_nothing() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("a.fw.json");
        Project::default().save(&path).unwrap();
        let mut d = Doc::open(&path).unwrap();
        let err = d
            .edit(
                // Op checks let a NaN fps through; the save check stops it.
                &[Op::SetSettings {
                    width: None,
                    height: None,
                    fps: Some(f64::NAN),
                    background: None,
                    motion_blur: None,
                    shutter_angle: None,
                    blur_samples: None,
                    loudness: None,
                    true_peak: None,
                }],
                "settings",
            )
            .unwrap_err()
            .to_string();
        assert!(err.contains("NaN or infinite"), "{err}");
        let saved = Doc::open(&path).unwrap().project.settings.fps;
        assert_eq!(saved, Project::default().settings.fps);
        assert!(d.undo().is_err(), "no undo step for an edit never saved");
    }

    #[test]
    fn media_paths_are_relative_inside_project() {
        let base = std::path::absolute(Path::new("proj")).unwrap();
        assert_eq!(
            media_ref(&base, &base.join("clips").join("a.mp4")),
            "clips/a.mp4"
        );
        assert!(media_ref(&base, Path::new("/elsewhere/b.mp4")).contains("elsewhere/b.mp4"));
    }
}
