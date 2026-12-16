//! Timeline thumbnails: small JPEGs of a source file at a time, made by
//! FFmpeg on a few worker threads and kept in memory.

use std::collections::{HashMap, VecDeque};
use std::path::PathBuf;
use std::sync::{Arc, Mutex, mpsc};

use anyhow::{Result, bail};

const WORKERS: usize = 3;
/// Cached thumbnails (about 3 KB each).
const KEEP: usize = 4000;

pub type Reply = Box<dyn FnOnce(Result<Arc<Vec<u8>>>) + Send>;

struct Job {
    src: PathBuf,
    t: f64,
    height: u32,
    reply: Reply,
}

type Key = (PathBuf, u64, u32);

#[derive(Default)]
struct Cache {
    map: HashMap<Key, Arc<Vec<u8>>>,
    order: VecDeque<Key>,
}

pub struct Thumbs {
    tx: Mutex<mpsc::Sender<Job>>,
    cache: Arc<Mutex<Cache>>,
}

impl Thumbs {
    pub fn start() -> Thumbs {
        let (tx, rx) = mpsc::channel::<Job>();
        let rx = Arc::new(Mutex::new(rx));
        let cache = Arc::new(Mutex::new(Cache::default()));
        for i in 0..WORKERS {
            let rx = rx.clone();
            let cache = cache.clone();
            let _ = std::thread::Builder::new()
                .name(format!("fw-thumb-{i}"))
                .spawn(move || worker(&rx, &cache));
        }
        Thumbs {
            tx: Mutex::new(tx),
            cache,
        }
    }

    pub fn get(&self, src: PathBuf, t: f64, height: u32, reply: Reply) {
        let hit = self
            .cache
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .map
            .get(&key(&src, t, height))
            .cloned();
        if let Some(jpg) = hit {
            return reply(Ok(jpg));
        }
        let job = Job {
            src,
            t,
            height,
            reply,
        };
        if let Err(mpsc::SendError(job)) =
            self.tx.lock().unwrap_or_else(|e| e.into_inner()).send(job)
        {
            (job.reply)(Err(anyhow::anyhow!("thumbnail workers stopped")));
        }
    }
}

fn worker(rx: &Mutex<mpsc::Receiver<Job>>, cache: &Mutex<Cache>) {
    loop {
        let Ok(job) = rx.lock().unwrap_or_else(|e| e.into_inner()).recv() else {
            return;
        };
        let out = make(&job.src, job.t, job.height).map(Arc::new);
        if let Ok(jpg) = &out {
            let key = key(&job.src, job.t, job.height);
            let mut c = cache.lock().unwrap_or_else(|e| e.into_inner());
            c.order.push_back(key.clone());
            c.map.insert(key, jpg.clone());
            while c.order.len() > KEEP {
                if let Some(old) = c.order.pop_front() {
                    c.map.remove(&old);
                }
            }
        }
        (job.reply)(out);
    }
}

fn key(src: &std::path::Path, t: f64, height: u32) -> Key {
    (
        src.to_path_buf(),
        (t.max(0.0) * 1000.0).round() as u64,
        height,
    )
}

fn make(src: &std::path::Path, t: f64, height: u32) -> Result<Vec<u8>> {
    let out = fw_media::proc::ffmpeg()
        .args(["-ss", &fw_media::proc::ts(t.max(0.0)), "-i"])
        .arg(src)
        .args([
            "-frames:v",
            "1",
            "-vf",
            &format!("scale=-2:{height}:flags=bilinear"),
            "-q:v",
            "6",
            "-f",
            "image2pipe",
            "-c:v",
            "mjpeg",
            "-",
        ])
        .output()?;
    if !out.status.success() || out.stdout.is_empty() {
        bail!(
            "no thumbnail: {}",
            String::from_utf8_lossy(&out.stderr).trim()
        );
    }
    Ok(out.stdout)
}
