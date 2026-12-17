//! Audio: decode for analysis, and the project mixer.

use std::io::{Read, Write};
use std::path::{Path, PathBuf};
use std::process::{Child, ChildStdout, Stdio};

use anyhow::{Context, Result, bail};
use fw_core::{Project, TrackKind};

use crate::loudness::{Analyzer, Measurement};
use crate::master::{self, Master, MasterReport, Sink};
use crate::{probe, proc};

/// Decodes a whole file (or a part) to mono f32 at `rate` Hz, for analysis
/// such as silence and beat detection.
pub fn decode_mono(path: &Path, rate: u32, from: f64, len: Option<f64>) -> Result<Vec<f32>> {
    let mut cmd = proc::ffmpeg();
    if from > 0.0 {
        cmd.args(["-ss", &proc::ts(from)]);
    }
    if let Some(l) = len {
        cmd.args(["-t", &proc::ts(l)]);
    }
    cmd.arg("-i").arg(path);
    cmd.args([
        "-vn",
        "-ac",
        "1",
        "-ar",
        &rate.to_string(),
        "-f",
        "f32le",
        "-",
    ]);
    let out = cmd.output().context("cannot start ffmpeg")?;
    if !out.status.success() && out.stdout.is_empty() {
        bail!(
            "cannot read audio of {}: {}",
            path.display(),
            String::from_utf8_lossy(&out.stderr).trim()
        );
    }
    Ok(out
        .stdout
        .as_chunks::<4>()
        .0
        .iter()
        .map(|b| f32::from_le_bytes(*b))
        .collect())
}

/// Resolves a clip `src` against the project folder.
pub fn resolve(base: &Path, src: &str) -> PathBuf {
    let p = Path::new(src);
    if p.is_absolute() {
        p.to_path_buf()
    } else {
        base.join(p)
    }
}

/// Streams stereo f32 samples of one file from a start time.
struct Source {
    child: Child,
    out: ChildStdout,
    buf: Vec<f32>,
    /// Absolute index (in samples since `start`) of `buf[0]`.
    base: u64,
    eof: bool,
}

impl Source {
    fn open(path: &Path, start: f64, rate: u32) -> Result<Source> {
        let mut cmd = proc::ffmpeg();
        if start > 0.0 {
            cmd.args(["-ss", &proc::ts(start)]);
        }
        cmd.arg("-i").arg(path);
        cmd.args([
            "-vn",
            "-sn",
            "-ac",
            "2",
            "-ar",
            &rate.to_string(),
            "-f",
            "f32le",
            "-",
        ]);
        cmd.stderr(Stdio::null());
        let mut child = cmd.spawn().context("cannot start ffmpeg")?;
        let out = child.stdout.take().context("no stdout")?;
        Ok(Source {
            child,
            out,
            buf: Vec::new(),
            base: 0,
            eof: false,
        })
    }

    /// Stereo sample at fractional frame position `pos` (linear interpolation).
    fn at(&mut self, pos: f64) -> (f32, f32) {
        let i = pos.floor().max(0.0) as u64;
        let frac = (pos - i as f64) as f32;
        if i < self.base {
            return (0.0, 0.0);
        }
        // Drop what we no longer need, keep reads in big blocks.
        let drop = (i - self.base) as usize;
        if drop > 8192 {
            let n = drop.min(self.buf.len() / 2) * 2;
            self.buf.drain(..n);
            self.base += (n / 2) as u64;
        }
        let need = ((i + 2 - self.base) as usize) * 2;
        while self.buf.len() < need && !self.eof {
            let mut raw = vec![0u8; 32 * 1024];
            match self.out.read(&mut raw) {
                Ok(0) | Err(_) => self.eof = true,
                Ok(n) => {
                    let n = n - n % 4;
                    self.buf.extend(
                        raw[..n]
                            .as_chunks::<4>()
                            .0
                            .iter()
                            .map(|b| f32::from_le_bytes(*b)),
                    );
                    // An odd trailing byte count is rare; ffmpeg writes whole samples.
                }
            }
        }
        let get = |k: u64, c: usize, buf: &Vec<f32>| -> f32 {
            let idx = ((k - self.base) as usize) * 2 + c;
            buf.get(idx).copied().unwrap_or(0.0)
        };
        let l = get(i, 0, &self.buf) * (1.0 - frac) + get(i + 1, 0, &self.buf) * frac;
        let r = get(i, 1, &self.buf) * (1.0 - frac) + get(i + 1, 1, &self.buf) * frac;
        (l, r)
    }
}

impl Drop for Source {
    fn drop(&mut self) {
        proc::kill(&mut self.child);
    }
}

struct Voice {
    clip: fw_core::Clip,
    path: PathBuf,
    src: Option<Source>,
    /// Source position in frames relative to the clip's in-point.
    pos: f64,
    done: bool,
}

/// Mixes all audible clips of a project to stereo f32, block by block.
pub struct Mixer {
    rate: u32,
    voices: Vec<Voice>,
    /// Next output frame index.
    cursor: u64,
    pub duration: f64,
    /// Loudness target of `mixdown` (from the project settings); `None`
    /// leaves the mix as it is.
    pub master: Option<Master>,
}

/// A mixed and encoded soundtrack.
#[derive(Debug, Clone)]
pub struct Mixdown {
    pub path: PathBuf,
    /// What the loudness mastering did, when there was a target.
    pub master: Option<MasterReport>,
}

impl Mixer {
    pub fn new(project: &Project, base: &Path) -> Result<Mixer> {
        let rate = project.settings.sample_rate.max(8000);
        let mut voices = Vec::new();
        for track in &project.tracks {
            if track.muted {
                continue;
            }
            for c in &track.clips {
                let Some(src) = &c.src else { continue };
                if c.muted || c.volume.is_const(0.0) {
                    continue;
                }
                let path = resolve(base, src);
                let info = match probe::probe(&path) {
                    Ok(i) => i,
                    Err(e) if track.kind == TrackKind::Audio => return Err(e),
                    Err(_) => continue,
                };
                if !info.has_audio {
                    continue;
                }
                voices.push(Voice {
                    clip: c.clone(),
                    path,
                    src: None,
                    pos: 0.0,
                    done: false,
                });
            }
        }
        voices.sort_by(|a, b| a.clip.start.total_cmp(&b.clip.start));
        Ok(Mixer {
            rate,
            voices,
            cursor: 0,
            duration: project.duration(),
            master: Master::from_settings(&project.settings),
        })
    }

    /// Continues mixing from timeline time `t`.
    pub fn seek(&mut self, t: f64) {
        self.seek_frame((t.max(0.0) * self.rate as f64).round() as u64);
    }

    fn seek_frame(&mut self, frame: u64) {
        self.cursor = frame;
        for v in &mut self.voices {
            v.src = None;
            v.done = false;
        }
    }

    /// Stops the mix at timeline time `t`.
    pub fn set_end(&mut self, t: f64) {
        self.duration = t;
    }

    pub fn is_silent(&self) -> bool {
        self.voices.is_empty()
    }

    pub fn rate(&self) -> u32 {
        self.rate
    }

    /// Fills `out` (interleaved stereo) with the next samples.
    pub fn render(&mut self, out: &mut [f32]) -> Result<()> {
        self.mix(out)?;
        soft_limit(out);
        Ok(())
    }

    /// The plain sum of the clips for the next samples.
    fn mix(&mut self, out: &mut [f32]) -> Result<()> {
        out.fill(0.0);
        let frames = out.len() / 2;
        let rate = self.rate as f64;
        let t0 = self.cursor as f64 / rate;
        let t1 = (self.cursor + frames as u64) as f64 / rate;
        for v in &mut self.voices {
            let c = &v.clip;
            if v.done || c.end() <= t0 || c.start >= t1 {
                if c.end() <= t0 {
                    v.done = true;
                    v.src = None;
                }
                continue;
            }
            if v.src.is_none() {
                let local = (t0 - c.start).max(0.0);
                let src_t = c.source_time(c.start + local);
                v.src = Some(Source::open(&v.path, src_t, self.rate)?);
                v.pos = 0.0;
            }
            let Some(src) = v.src.as_mut() else { continue };
            let const_speed = (!c.speed.is_animated()).then(|| c.speed.at(0.0));
            let const_vol = (!c.volume.is_animated()).then(|| c.volume.at(0.0));
            let mut speed = 1.0;
            let mut vol = 1.0;
            for k in 0..frames {
                let t = (self.cursor + k as u64) as f64 / rate;
                if t < c.start || t >= c.end() {
                    continue;
                }
                let local = t - c.start;
                if k % 64 == 0 || k == 0 {
                    speed = const_speed.unwrap_or_else(|| c.speed.at(local));
                    vol = const_vol.unwrap_or_else(|| c.volume.at(local));
                }
                let mut g = vol;
                if c.fade_in > 0.0 && local < c.fade_in {
                    g *= local / c.fade_in;
                }
                let left = c.duration - local;
                if c.fade_out > 0.0 && left < c.fade_out {
                    g *= left / c.fade_out;
                }
                let (l, r) = src.at(v.pos);
                out[2 * k] += l * g as f32;
                out[2 * k + 1] += r * g as f32;
                v.pos += speed;
            }
        }
        self.cursor += frames as u64;
        Ok(())
    }

    /// Mixes frames `start..end` into `sink` in blocks. The soft limiter
    /// runs only with `limit`; mastering brings its own limiter.
    fn pass(
        &mut self,
        (start, end): (u64, u64),
        limit: bool,
        cancel: &dyn Fn() -> bool,
        sink: &mut Sink,
    ) -> Result<()> {
        if self.cursor != start {
            self.seek_frame(start);
        }
        let mut block = vec![0f32; 2 * 4800];
        while self.cursor < end {
            if cancel() {
                bail!("cancelled");
            }
            let b = &mut block[..((end - self.cursor) as usize).min(4800) * 2];
            self.mix(b)?;
            if limit {
                soft_limit(b);
            }
            sink(b)?;
        }
        Ok(())
    }

    /// Loudness of the mix from the current position to the end, as an
    /// export without a loudness target would sound.
    pub fn measure(&mut self, cancel: &dyn Fn() -> bool) -> Result<Measurement> {
        let range = (
            self.cursor,
            (self.duration * self.rate as f64).round() as u64,
        );
        let mut meter = Analyzer::new(self.rate);
        self.pass(range, true, cancel, &mut |b| {
            meter.push(b);
            Ok(())
        })?;
        Ok(meter.finish())
    }

    /// Mixes from the current position to the end into `out`, block by
    /// block. With a loudness target the mix is measured first, then turned
    /// to the target and true-peak limited; without one it is exactly what
    /// [`Mixer::render`] gives in blocks of 4800 frames.
    pub fn stream(
        &mut self,
        cancel: &dyn Fn() -> bool,
        out: &mut Sink,
    ) -> Result<Option<MasterReport>> {
        let range = (
            self.cursor,
            (self.duration * self.rate as f64).round() as u64,
        );
        let rate = self.rate;
        let Some(m) = self.master else {
            self.pass(range, true, cancel, out)?;
            return Ok(None);
        };
        let plan = master::plan(m, rate, &mut |sink| self.pass(range, false, cancel, sink))?;
        let report = plan.run(rate, &mut |sink| self.pass(range, false, cancel, sink), out)?;
        Ok(Some(report))
    }

    /// Mixes the project and encodes it to `out` (Opus for `.opus`, else AAC),
    /// mastered to the loudness target when there is one (see `stream`), and
    /// encoded again while the file misses it (see [`master::land`]).
    /// Returns `None` when there is no audio at all.
    pub fn mixdown(mut self, out: &Path, cancel: &dyn Fn() -> bool) -> Result<Option<Mixdown>> {
        if self.is_silent() {
            return Ok(None);
        }
        let start = self.cursor;
        let mut report = self.encode(out, cancel)?;
        if let Some(first) = report.take() {
            let mut again = |m: Master, to: &Path| -> Result<MasterReport> {
                self.master = Some(m);
                self.seek_frame(start);
                self.encode(to, cancel)?
                    .context("the audio encoder stopped early")
            };
            report = Some(master::land(first, out, &mut again)?);
        }
        Ok(Some(Mixdown {
            path: out.to_path_buf(),
            master: report,
        }))
    }

    /// Streams the mix into ffmpeg, which encodes it to `out`.
    fn encode(&mut self, out: &Path, cancel: &dyn Fn() -> bool) -> Result<Option<MasterReport>> {
        let mut cmd = proc::ffmpeg();
        cmd.args([
            "-y",
            "-f",
            "f32le",
            "-ar",
            &self.rate.to_string(),
            "-ac",
            "2",
            "-i",
            "-",
        ]);
        let opus = out
            .extension()
            .is_some_and(|e| e.eq_ignore_ascii_case("opus"));
        let codec: &[&str] = if opus {
            &["-c:a", "libopus", "-b:a", "160k"]
        } else {
            &["-c:a", "aac", "-b:a", "192k"]
        };
        cmd.args(codec).arg(out);
        cmd.stdin(Stdio::piped());
        let mut child = cmd.spawn().context("cannot start ffmpeg")?;
        let err = proc::drain_stderr(child.stderr.take());
        let mut stdin = child.stdin.take().context("no stdin")?;
        let mut bytes = Vec::with_capacity(2 * 4800 * 4);
        let mut broken = false;
        let mut write = |block: &[f32]| -> Result<()> {
            bytes.clear();
            for s in block {
                bytes.extend_from_slice(&s.to_le_bytes());
            }
            if stdin.write_all(&bytes).is_err() {
                broken = true;
                bail!("the audio encoder stopped reading");
            }
            Ok(())
        };
        let report = match self.stream(cancel, &mut write) {
            Ok(r) => r,
            // The encoder quit early; its own error below says why.
            Err(_) if broken => None,
            Err(e) => {
                proc::kill(&mut child);
                return Err(e);
            }
        };
        drop(stdin);
        let status = child.wait()?;
        let msg = err.join().unwrap_or_default();
        if !status.success() {
            bail!("audio encode failed: {msg}");
        }
        Ok(report)
    }
}

/// Soft limit so loud mixes never clip hard.
fn soft_limit(out: &mut [f32]) {
    for s in out.iter_mut() {
        if s.abs() > 0.9 {
            *s = s.signum() * (0.9 + (s.abs() - 0.9).tanh() * 0.1);
        }
    }
}
