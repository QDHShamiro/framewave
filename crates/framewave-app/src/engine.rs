//! Preview frames: one thread owns the GPU renderer and answers frame
//! requests with JPEGs. Only the newest waiting request is rendered, so a
//! slow frame never builds a queue while scrubbing or playing.

use std::path::{Path, PathBuf};
use std::sync::mpsc;
use std::time::SystemTime;

use anyhow::{Context, Result};
use fw_core::Project;
use fw_render::{RenderOptions, Renderer};

/// Longest side of a preview frame in pixels.
pub const PREVIEW_MAX: f64 = 960.0;

pub type Reply = Box<dyn FnOnce(Option<Result<Vec<u8>>>) + Send>;

enum Req {
    Open(PathBuf),
    /// `None` reply = skipped because a newer request is waiting.
    Frame {
        t: f64,
        reply: Reply,
    },
}

pub struct Engine {
    tx: mpsc::Sender<Req>,
}

impl Engine {
    pub fn start() -> Engine {
        let (tx, rx) = mpsc::channel();
        std::thread::Builder::new()
            .name("fw-preview".into())
            .spawn(move || run(rx))
            .expect("start preview thread");
        Engine { tx }
    }

    pub fn open(&self, path: PathBuf) {
        let _ = self.tx.send(Req::Open(path));
    }

    pub fn frame(&self, t: f64, reply: Reply) {
        if let Err(mpsc::SendError(Req::Frame { reply, .. })) =
            self.tx.send(Req::Frame { t, reply })
        {
            reply(Some(Err(anyhow::anyhow!("preview thread stopped"))));
        }
    }
}

#[derive(Default)]
struct State {
    path: Option<PathBuf>,
    stamp: Option<SystemTime>,
    project: Option<Project>,
    renderer: Option<Renderer>,
}

fn run(rx: mpsc::Receiver<Req>) {
    let mut s = State::default();
    while let Ok(first) = rx.recv() {
        // Keep only the newest frame request; answer older ones as skipped.
        let mut frame: Option<(f64, Reply)> = None;
        let mut next = Some(first);
        while let Some(req) = next {
            match req {
                Req::Open(p) => s.open(p),
                Req::Frame { t, reply } => {
                    if let Some((_, old)) = frame.replace((t, reply)) {
                        old(None);
                    }
                }
            }
            next = rx.try_recv().ok();
        }
        if let Some((t, reply)) = frame {
            reply(Some(s.frame(t)));
        }
    }
}

impl State {
    fn open(&mut self, path: PathBuf) {
        if self.path.as_deref() != Some(path.as_path()) {
            *self = State {
                path: Some(path),
                ..State::default()
            };
        }
    }

    fn frame(&mut self, t: f64) -> Result<Vec<u8>> {
        let path = self.path.clone().context("no project open")?;
        self.refresh(&path)?;
        let project = self.project.as_ref().context("no project loaded")?;
        let s = &project.settings;
        let scale = (PREVIEW_MAX / s.width.max(s.height) as f64).min(1.0);
        if self.renderer.as_ref().is_none_or(|r| r.opts.scale != scale) {
            let opts = RenderOptions {
                scale,
                proxies: true,
                ..RenderOptions::default()
            };
            self.renderer = Some(Renderer::new(&framewave::store::base_of(&path), opts)?);
        }
        let r = self.renderer.as_mut().expect("renderer just made");
        let (w, h, rgba) = r.frame_rgba(project, t.max(0.0))?;
        jpeg(w, h, &rgba)
    }

    /// Reloads the project when the file changed (an edit from the app, the
    /// CLI or an AI agent). A half-written file keeps the last good project.
    fn refresh(&mut self, path: &Path) -> Result<()> {
        let stamp = std::fs::metadata(path).and_then(|m| m.modified()).ok();
        if self.project.is_some() && stamp == self.stamp {
            return Ok(());
        }
        match Project::load(path) {
            Ok(p) => {
                self.project = Some(p);
                self.stamp = stamp;
                if let Some(r) = &mut self.renderer {
                    r.reload_plugins();
                }
                Ok(())
            }
            Err(e) if self.project.is_none() => Err(e),
            Err(_) => Ok(()),
        }
    }
}

pub fn jpeg(w: u32, h: u32, rgba: &[u8]) -> Result<Vec<u8>> {
    let mut out = Vec::with_capacity(rgba.len() / 8);
    jpeg_encoder::Encoder::new(&mut out, 85).encode(
        rgba,
        u16::try_from(w)?,
        u16::try_from(h)?,
        jpeg_encoder::ColorType::Rgba,
    )?;
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;
    use fw_core::{Clip, Track, TrackKind};

    #[test]
    fn jpeg_has_the_right_header() {
        let rgba = vec![200u8; 16 * 8 * 4];
        let out = jpeg(16, 8, &rgba).unwrap();
        assert_eq!(&out[..2], &[0xFF, 0xD8]);
        assert_eq!(&out[out.len() - 2..], &[0xFF, 0xD9]);
    }

    #[test]
    fn serves_frames_and_follows_file_changes() {
        let dir = tempfile::tempdir().unwrap();
        if let Err(e) = Renderer::new(dir.path(), RenderOptions::default()) {
            eprintln!("skipped: no GPU ({e:#})");
            return;
        }
        let path = dir.path().join("t.fw.json");
        let mut p = Project::with_size(1920, 1080, 30.0);
        let mut c = Clip::new(0.0, 2.0);
        c.id = "c1".into();
        c.color = Some("#ff0000".into());
        p.tracks.push(Track {
            id: "v1".into(),
            kind: TrackKind::Video,
            name: None,
            muted: false,
            hidden: false,
            clips: vec![c],
        });
        p.save(&path).unwrap();

        let engine = Engine::start();
        engine.open(path.clone());
        let get = |t: f64| {
            let (tx, rx) = mpsc::channel();
            engine.frame(t, Box::new(move |r| tx.send(r).unwrap()));
            rx.recv().unwrap()
        };
        let first = get(0.5).expect("newest request is rendered").unwrap();
        assert_eq!(&first[..2], &[0xFF, 0xD8]);

        // A request that is overtaken is answered as skipped, never dropped.
        let (tx, rx) = mpsc::channel();
        for t in [0.1, 0.2, 0.3] {
            let tx = tx.clone();
            engine.frame(t, Box::new(move |r| tx.send(r.map(|x| x.is_ok())).unwrap()));
        }
        let answers: Vec<_> = (0..3).map(|_| rx.recv().unwrap()).collect();
        assert_eq!(answers.last(), Some(&Some(true)));

        // An edit from outside (another colour) changes the next frame.
        std::thread::sleep(std::time::Duration::from_millis(20));
        let clip = p
            .tracks
            .iter_mut()
            .flat_map(|t| t.clips.iter_mut())
            .find(|c| c.id == "c1")
            .unwrap();
        clip.color = Some("#0000ff".into());
        p.save(&path).unwrap();
        let second = get(0.5).expect("rendered").unwrap();
        assert_ne!(first, second);
    }
}
