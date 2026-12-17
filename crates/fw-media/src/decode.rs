//! Video and image decoding through an ffmpeg pipe.
//!
//! A [`VideoReader`] streams frames of one file at a fixed size in a
//! background thread (a few frames ahead, bounded memory) and seeks by
//! restarting ffmpeg with `-ss`, which is fast and frame-accurate.

use std::io::Read;
use std::path::{Path, PathBuf};
use std::process::Child;
use std::thread::JoinHandle;

use anyhow::{Context, Result, bail};
use crossbeam_channel::{Receiver, Sender, bounded};

use crate::proc;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PixelFormat {
    /// Planar Y, U, V (BT.709, limited range), chroma at half size.
    I420,
    /// 8-bit RGBA, straight alpha.
    Rgba,
}

#[derive(Debug, Clone)]
pub struct Frame {
    pub width: u32,
    pub height: u32,
    pub format: PixelFormat,
    pub data: Vec<u8>,
    /// Source time of this frame in seconds.
    pub t: f64,
}

pub fn frame_len(w: u32, h: u32, f: PixelFormat) -> usize {
    match f {
        PixelFormat::I420 => (w * h + 2 * (w / 2) * (h / 2)) as usize,
        PixelFormat::Rgba => (w * h * 4) as usize,
    }
}

fn hwaccel() -> Option<String> {
    match std::env::var("FRAMEWAVE_HWACCEL") {
        Ok(v) if v == "none" || v.is_empty() => None,
        Ok(v) => Some(v),
        Err(_) => Some("auto".into()),
    }
}

fn scale_filter(w: u32, h: u32, fmt: PixelFormat, fps: Option<f64>) -> String {
    let mut vf = String::new();
    if let Some(f) = fps {
        vf.push_str(&format!("fps={},", crate::encode::fps_str(f)));
    }
    match fmt {
        PixelFormat::I420 => vf.push_str(&format!(
            "scale={w}:{h}:flags=bicubic:out_color_matrix=bt709:out_range=tv,format=yuv420p"
        )),
        PixelFormat::Rgba => vf.push_str(&format!("scale={w}:{h}:flags=lanczos,format=rgba")),
    }
    vf
}

/// Decodes one picture (image file, or a video frame at `t`) as RGBA.
/// SVGs are drawn by resvg at exactly `w`x`h`, without FFmpeg.
pub fn decode_image(path: &Path, w: u32, h: u32, t: f64) -> Result<Frame> {
    if crate::svg::is_svg_path(path) {
        return crate::svg::decode(path, w, h, t);
    }
    let mut cmd = proc::ffmpeg();
    if t > 0.0 {
        cmd.args(["-ss", &proc::ts(t)]);
    }
    cmd.arg("-i").arg(path);
    cmd.args([
        "-frames:v",
        "1",
        "-an",
        "-vf",
        &scale_filter(w, h, PixelFormat::Rgba, None),
    ]);
    cmd.args(["-f", "rawvideo", "-"]);
    let out = cmd.output().context("cannot start ffmpeg")?;
    let len = frame_len(w, h, PixelFormat::Rgba);
    if out.stdout.len() < len {
        bail!(
            "cannot decode {}: {}",
            path.display(),
            String::from_utf8_lossy(&out.stderr).trim()
        );
    }
    let mut data = out.stdout;
    data.truncate(len);
    Ok(Frame {
        width: w,
        height: h,
        format: PixelFormat::Rgba,
        data,
        t,
    })
}

struct Running {
    child: Child,
    rx: Receiver<Frame>,
    recycle: Sender<Vec<u8>>,
    reader: Option<JoinHandle<()>>,
    err: Option<JoinHandle<String>>,
    received: u64,
}

impl Drop for Running {
    fn drop(&mut self) {
        proc::kill(&mut self.child);
        // Unblock the reader thread, then join it.
        while self.rx.try_recv().is_ok() {}
        if let Some(r) = self.reader.take() {
            let _ = r.join();
        }
    }
}

/// Streams video frames of one file at a fixed size and frame rate.
pub struct VideoReader {
    path: PathBuf,
    pub width: u32,
    pub height: u32,
    pub fps: f64,
    duration: f64,
    run: Option<Running>,
    current: Option<Frame>,
    /// Source time of the next frame the pipe will deliver.
    next_t: f64,
    eof: bool,
    hw: Option<String>,
    pub seeks: u64,
}

impl VideoReader {
    /// `fps` is the source frame rate (from probe); `duration` its length.
    pub fn new(path: &Path, width: u32, height: u32, fps: f64, duration: f64) -> Self {
        VideoReader {
            path: path.to_path_buf(),
            width: width.max(2) & !1,
            height: height.max(2) & !1,
            fps: if fps > 0.0 { fps } else { 30.0 },
            duration,
            run: None,
            current: None,
            next_t: 0.0,
            eof: false,
            hw: hwaccel(),
            seeks: 0,
        }
    }

    fn start(&mut self, t: f64) -> Result<()> {
        self.run = None;
        self.eof = false;
        self.seeks += 1;
        let (w, h) = (self.width, self.height);
        let len = frame_len(w, h, PixelFormat::I420);
        let mut cmd = proc::ffmpeg();
        if let Some(hw) = &self.hw {
            cmd.args(["-hwaccel", hw]);
        }
        if t > 0.0 {
            cmd.args(["-ss", &proc::ts(t)]);
        }
        cmd.arg("-i").arg(&self.path);
        cmd.args([
            "-an",
            "-sn",
            "-dn",
            "-vf",
            &scale_filter(w, h, PixelFormat::I420, Some(self.fps)),
        ]);
        cmd.args(["-f", "rawvideo", "-"]);
        let mut child = cmd
            .spawn()
            .context("cannot start ffmpeg (is it installed?)")?;
        let err = Some(proc::drain_stderr(child.stderr.take()));
        let mut out = child.stdout.take().context("no ffmpeg stdout")?;
        let (tx, rx) = bounded::<Frame>(3);
        let (recycle, pool) = bounded::<Vec<u8>>(5);
        let fps = self.fps;
        let reader = std::thread::Builder::new()
            .name("fw-decode".into())
            .spawn(move || {
                let mut k = 0u64;
                loop {
                    let mut buf = pool.try_recv().unwrap_or_default();
                    buf.resize(len, 0);
                    if out.read_exact(&mut buf).is_err() {
                        break;
                    }
                    let f = Frame {
                        width: w,
                        height: h,
                        format: PixelFormat::I420,
                        data: buf,
                        t: t + k as f64 / fps,
                    };
                    k += 1;
                    if tx.send(f).is_err() {
                        break;
                    }
                }
            })?;
        self.run = Some(Running {
            child,
            rx,
            recycle,
            reader: Some(reader),
            err,
            received: 0,
        });
        self.next_t = t;
        Ok(())
    }

    fn recv(&mut self) -> Result<Option<Frame>> {
        let Some(run) = self.run.as_mut() else {
            return Ok(None);
        };
        match run.rx.recv() {
            Ok(f) => {
                run.received += 1;
                self.next_t = f.t + 1.0 / self.fps;
                Ok(Some(f))
            }
            Err(_) => {
                let received = run.received;
                let err = run
                    .err
                    .take()
                    .and_then(|e| e.join().ok())
                    .unwrap_or_default();
                self.run = None;
                self.eof = true;
                if received == 0 && self.current.is_none() {
                    if self.hw.is_some() {
                        // Hardware decode failed for this file: retry on the CPU.
                        self.hw = None;
                        let t = self.next_t;
                        self.start(t)?;
                        return self.recv();
                    }
                    bail!(
                        "cannot decode {}: {}",
                        self.path.display(),
                        if err.is_empty() { "no frames" } else { &err }
                    );
                }
                Ok(None)
            }
        }
    }

    /// Starts decoding at `t` in the background without waiting, so the
    /// first frame is ready when the clip comes up.
    pub fn prefetch(&mut self, t: f64) -> Result<()> {
        if self.run.is_none() && self.current.is_none() {
            self.start(t.max(0.0))?;
        }
        Ok(())
    }

    /// Source time of the next frame in the pipe.
    pub fn next_t(&self) -> f64 {
        self.next_t
    }

    pub fn path(&self) -> &Path {
        &self.path
    }

    /// The frame shown at source time `t` (holds the last frame after the end).
    pub fn frame_at(&mut self, t: f64) -> Result<&Frame> {
        let fd = 1.0 / self.fps;
        let t = if self.duration > 0.0 {
            t.clamp(0.0, (self.duration - fd * 0.5).max(0.0))
        } else {
            t.max(0.0)
        };
        let eps = fd * 0.01;
        let covers = |f: &Frame| f.t <= t + eps && t < f.t + fd - eps;
        if let Some(c) = &self.current
            && covers(c)
        {
            return Ok(self.current.as_ref().unwrap_or_else(|| unreachable!()));
        }
        let behind = self.current.as_ref().is_some_and(|c| t < c.t - eps);
        let far = t > self.next_t + 2.0;
        if self.run.is_none() && !self.eof || behind || far || (self.eof && t < self.next_t - eps) {
            self.current = None;
            self.start(t)?;
        }
        loop {
            if let Some(c) = &self.current
                && (covers(c) || c.t > t)
            {
                break;
            }
            match self.recv()? {
                Some(f) => {
                    if let Some(old) = self.current.replace(f)
                        && let Some(run) = &self.run
                    {
                        let _ = run.recycle.try_send(old.data);
                    }
                }
                None => break,
            }
        }
        self.current.as_ref().context("no frame decoded")
    }
}
