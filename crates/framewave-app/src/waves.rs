//! Timeline waveforms: the loudness peaks of a source file, 100 per second,
//! one byte each. Read once per file with FFmpeg (streamed, so a three-hour
//! file never sits in memory) and kept for the session.

use std::collections::HashMap;
use std::io::Read;
use std::path::{Path, PathBuf};
use std::process::Stdio;
use std::sync::{Arc, Mutex};

use anyhow::{Context, Result, bail};

/// Peaks per second of audio.
pub const RATE: u32 = 100;
/// Decode rate: 40 samples make one peak.
const DECODE_HZ: u32 = 4000;
const PER_PEAK: usize = (DECODE_HZ / RATE) as usize;

pub type Reply = Box<dyn FnOnce(Result<Arc<Vec<u8>>>) + Send>;

enum Slot {
    Ready(Arc<Vec<u8>>),
    /// Being read; these wait for it.
    Pending(Vec<Reply>),
}

#[derive(Default)]
pub struct Waves {
    files: Arc<Mutex<HashMap<PathBuf, Slot>>>,
}

impl Waves {
    /// Calls `reply` with the peaks of `src`. Asking for a file that is being
    /// read joins that read instead of starting another.
    pub fn get(&self, src: PathBuf, reply: Reply) {
        let mut files = self.files.lock().unwrap_or_else(|e| e.into_inner());
        match files.get_mut(&src) {
            Some(Slot::Ready(peaks)) => {
                let peaks = peaks.clone();
                drop(files);
                return reply(Ok(peaks));
            }
            Some(Slot::Pending(waiting)) => return waiting.push(reply),
            None => {}
        }
        files.insert(src.clone(), Slot::Pending(vec![reply]));
        drop(files);
        let shared = self.files.clone();
        let spawned = std::thread::Builder::new()
            .name("fw-wave".into())
            .spawn(move || finish(&shared, src, peaks));
        if let Err(e) = spawned {
            eprintln!("framewave: cannot start waveform thread: {e}");
        }
    }
}

/// Runs `read` and hands the result to everyone waiting for `src`. A failed
/// read is forgotten, so the next request tries again.
fn finish(
    files: &Mutex<HashMap<PathBuf, Slot>>,
    src: PathBuf,
    read: impl FnOnce(&Path) -> Result<Vec<u8>>,
) {
    let res = read(&src).map(Arc::new);
    let waiting = {
        let mut files = files.lock().unwrap_or_else(|e| e.into_inner());
        let old = match &res {
            Ok(p) => files.insert(src, Slot::Ready(p.clone())),
            Err(_) => files.remove(&src),
        };
        match old {
            Some(Slot::Pending(w)) => w,
            _ => Vec::new(),
        }
    };
    for reply in waiting {
        reply(match &res {
            Ok(p) => Ok(p.clone()),
            Err(e) => Err(anyhow::anyhow!("{e:#}")),
        });
    }
}

/// Reads the peaks of a file. Files without sound give an error.
pub fn peaks(path: &Path) -> Result<Vec<u8>> {
    let mut child = fw_media::proc::ffmpeg()
        .arg("-i")
        .arg(path)
        .args([
            "-vn",
            "-ac",
            "1",
            "-ar",
            &DECODE_HZ.to_string(),
            "-f",
            "f32le",
            "-",
        ])
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .context("cannot start ffmpeg")?;
    let err = fw_media::proc::drain_stderr(child.stderr.take());
    let mut out = child.stdout.take().context("no ffmpeg output")?;
    let mut buf = vec![0u8; PER_PEAK * 4 * 256];
    let mut peaks = Vec::new();
    let mut fill = 0;
    loop {
        let n = out.read(&mut buf[fill..])?;
        fill += n;
        let whole = if n == 0 {
            fill
        } else {
            fill - fill % (PER_PEAK * 4)
        };
        peaks.extend(fold(&buf[..whole]));
        buf.copy_within(whole..fill, 0);
        fill -= whole;
        if n == 0 {
            break;
        }
    }
    let status = child.wait()?;
    let err = err.join().unwrap_or_default();
    if peaks.is_empty() {
        bail!("no sound in {}: {}", path.display(), err.trim());
    }
    if !status.success() {
        eprintln!(
            "framewave: waveform of {} may be cut short: {}",
            path.display(),
            err.trim()
        );
    }
    Ok(peaks)
}

/// f32le samples → one byte per `PER_PEAK` samples (the loudest one).
fn fold(bytes: &[u8]) -> impl Iterator<Item = u8> + '_ {
    bytes.chunks(PER_PEAK * 4).map(|chunk| {
        let peak = chunk
            .as_chunks::<4>()
            .0
            .iter()
            .map(|b| f32::from_le_bytes(*b).abs())
            .fold(0.0f32, f32::max);
        (peak.min(1.0) * 255.0).round() as u8
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn samples(v: &[f32]) -> Vec<u8> {
        v.iter().flat_map(|s| s.to_le_bytes()).collect()
    }

    #[test]
    fn folds_to_the_loudest_sample() {
        let mut v = vec![0.0f32; PER_PEAK * 2 + 3];
        v[5] = -0.5;
        v[PER_PEAK + 1] = 2.0;
        v[PER_PEAK * 2 + 1] = 0.25;
        let out: Vec<u8> = fold(&samples(&v)).collect();
        assert_eq!(out, vec![128, 255, 64]);
    }

    #[test]
    fn waiting_callers_share_one_read() {
        let files = Mutex::new(HashMap::new());
        let (tx, rx) = std::sync::mpsc::channel();
        let replies: Vec<Reply> = (0..3)
            .map(|_| {
                let tx = tx.clone();
                Box::new(move |r: Result<Arc<Vec<u8>>>| tx.send(r.unwrap().len()).unwrap()) as Reply
            })
            .collect();
        files
            .lock()
            .unwrap()
            .insert(PathBuf::from("a"), Slot::Pending(replies));
        let mut reads = 0;
        finish(&files, PathBuf::from("a"), |_| {
            reads += 1;
            Ok(vec![1, 2, 3])
        });
        assert_eq!(reads, 1);
        assert_eq!(rx.try_iter().collect::<Vec<_>>(), vec![3, 3, 3]);
        assert!(matches!(
            files.lock().unwrap().get(Path::new("a")),
            Some(Slot::Ready(_))
        ));
    }

    #[test]
    fn reads_a_real_file() {
        let dir = tempfile::tempdir().unwrap();
        let wav = dir.path().join("tone.wav");
        let ok = fw_media::proc::ffmpeg()
            .args(["-f", "lavfi", "-i", "sine=frequency=440:duration=2", "-y"])
            .arg(&wav)
            .status()
            .map(|s| s.success())
            .unwrap_or(false);
        if !ok {
            eprintln!("skipped: no ffmpeg");
            return;
        }
        let p = peaks(&wav).unwrap();
        assert!((195..=205).contains(&p.len()), "{} peaks for 2 s", p.len());
        assert!(p[50] > 20, "tone is audible: {}", p[50]);
    }
}
