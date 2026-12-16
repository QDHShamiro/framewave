use anyhow::Result;

use crate::model::Project;
use crate::ops::{Applied, Op, apply_all};

/// A project plus undo/redo. Every batch of ops is one undo step, so an AI
/// agent's whole edit can be undone with one click.
pub struct Editor {
    project: Project,
    undo: Vec<Project>,
    redo: Vec<Project>,
    limit: usize,
}

impl Editor {
    pub fn new(project: Project) -> Self {
        Editor {
            project,
            undo: Vec::new(),
            redo: Vec::new(),
            limit: 200,
        }
    }

    pub fn project(&self) -> &Project {
        &self.project
    }

    pub fn into_project(self) -> Project {
        self.project
    }

    /// Applies all ops or none: on an error the project is unchanged.
    pub fn edit(&mut self, ops: &[Op]) -> Result<Applied> {
        let mut next = self.project.clone();
        let applied = apply_all(&mut next, ops)?;
        self.push_undo();
        self.project = next;
        Ok(applied)
    }

    /// Replaces the project (e.g. after an AI helper rebuilt the timeline).
    pub fn replace(&mut self, project: Project) {
        self.push_undo();
        self.project = project;
    }

    fn push_undo(&mut self) {
        self.undo.push(self.project.clone());
        if self.undo.len() > self.limit {
            self.undo.remove(0);
        }
        self.redo.clear();
    }

    pub fn undo(&mut self) -> bool {
        match self.undo.pop() {
            Some(prev) => {
                self.redo.push(std::mem::replace(&mut self.project, prev));
                true
            }
            None => false,
        }
    }

    pub fn redo(&mut self) -> bool {
        match self.redo.pop() {
            Some(next) => {
                self.undo.push(std::mem::replace(&mut self.project, next));
                true
            }
            None => false,
        }
    }

    pub fn can_undo(&self) -> bool {
        !self.undo.is_empty()
    }

    pub fn can_redo(&self) -> bool {
        !self.redo.is_empty()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::Clip;

    #[test]
    fn undo_redo_and_atomic_batches() {
        let mut e = Editor::new(Project::default());
        e.edit(&[Op::AddClip {
            track: "v1".into(),
            clip: Clip::media("a.mp4", 0.0, 2.0),
        }])
        .unwrap();
        assert!(
            e.edit(&[
                Op::Split {
                    clip: "c1".into(),
                    at: 1.0
                },
                Op::Split {
                    clip: "nope".into(),
                    at: 1.0
                }
            ])
            .is_err()
        );
        assert_eq!(e.project().track("v1").unwrap().clips.len(), 1);
        e.edit(&[Op::Split {
            clip: "c1".into(),
            at: 1.0,
        }])
        .unwrap();
        assert_eq!(e.project().track("v1").unwrap().clips.len(), 2);
        assert!(e.undo());
        assert_eq!(e.project().track("v1").unwrap().clips.len(), 1);
        assert!(e.redo());
        assert_eq!(e.project().track("v1").unwrap().clips.len(), 2);
    }
}
