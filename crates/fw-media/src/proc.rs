use std::io::Read;
use std::path::PathBuf;
use std::process::{Child, ChildStderr, Command, Stdio};
use std::sync::{Arc, Condvar, Mutex, OnceLock};
use std::thread::JoinHandle;

/// Path of the ffmpeg binary: `FRAMEWAVE_FFMPEG`, else an ffmpeg next to the
/// running program (so it can ship in the same folder), else `ffmpeg` from PATH.
pub fn ffmpeg_path() -> PathBuf {
    if let Some(p) = std::env::var_os("FRAMEWAVE_FFMPEG") {
        return p.into();
    }
    beside_exe(if cfg!(windows) {
        "ffmpeg.exe"
    } else {
        "ffmpeg"
    })
    .unwrap_or_else(|| "ffmpeg".into())
}

/// `name` in the folder of the running program, if it is there.
fn beside_exe(name: &str) -> Option<PathBuf> {
    let p = std::env::current_exe().ok()?.parent()?.join(name);
    p.is_file().then_some(p)
}

pub fn ffprobe_path() -> PathBuf {
    if let Some(p) = std::env::var_os("FRAMEWAVE_FFPROBE") {
        return p.into();
    }
    let ff = ffmpeg_path();
    match ff.parent() {
        Some(dir) if !dir.as_os_str().is_empty() => dir.join(if cfg!(windows) {
            "ffprobe.exe"
        } else {
            "ffprobe"
        }),
        _ => "ffprobe".into(),
    }
}

/// An ffmpeg/ffprobe command that never opens a console window and runs at
/// below-normal priority, so long renders don't freeze the PC.
pub fn command(program: PathBuf) -> Command {
    let mut c = Command::new(program);
    c.stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        const CREATE_NO_WINDOW: u32 = 0x0800_0000;
        const BELOW_NORMAL_PRIORITY_CLASS: u32 = 0x0000_4000;
        c.creation_flags(CREATE_NO_WINDOW | BELOW_NORMAL_PRIORITY_CLASS);
    }
    c
}

pub fn ffmpeg() -> Command {
    let mut c = command(ffmpeg_path());
    c.args(["-hide_banner", "-nostdin", "-loglevel", "error"]);
    c
}

pub fn ffprobe() -> Command {
    let mut c = command(ffprobe_path());
    c.args(["-hide_banner", "-loglevel", "error"]);
    c
}

/// Collects stderr in the background so a chatty ffmpeg can never block on a
/// full pipe. Keeps the last 8 KB.
pub fn drain_stderr(err: Option<ChildStderr>) -> JoinHandle<String> {
    std::thread::spawn(move || {
        let mut out = Vec::new();
        if let Some(mut e) = err {
            let mut buf = [0u8; 4096];
            while let Ok(n) = e.read(&mut buf) {
                if n == 0 {
                    break;
                }
                out.extend_from_slice(&buf[..n]);
                if out.len() > 16 * 1024 {
                    out.drain(..out.len() - 8 * 1024);
                }
            }
        }
        String::from_utf8_lossy(&out).trim().to_string()
    })
}

pub fn kill(child: &mut Child) {
    let _ = child.kill();
    let _ = child.wait();
}

/// Limits background jobs (proxies, analysis) so they never eat the whole PC.
/// Render decoders do not use it: a render needs its decoders at once.
pub struct JobSlots {
    max: usize,
    used: Mutex<usize>,
    cv: Condvar,
}

pub struct JobSlot(Arc<JobSlots>);

impl JobSlots {
    pub fn global() -> Arc<JobSlots> {
        static SLOTS: OnceLock<Arc<JobSlots>> = OnceLock::new();
        SLOTS
            .get_or_init(|| {
                let max = std::env::var("FRAMEWAVE_JOBS")
                    .ok()
                    .and_then(|v| v.parse().ok())
                    .unwrap_or(2usize)
                    .max(1);
                Arc::new(JobSlots {
                    max,
                    used: Mutex::new(0),
                    cv: Condvar::new(),
                })
            })
            .clone()
    }

    pub fn acquire(self: &Arc<Self>) -> JobSlot {
        let mut used = self.used.lock().unwrap_or_else(|e| e.into_inner());
        while *used >= self.max {
            used = self.cv.wait(used).unwrap_or_else(|e| e.into_inner());
        }
        *used += 1;
        JobSlot(self.clone())
    }
}

impl Drop for JobSlot {
    fn drop(&mut self) {
        let mut used = self.0.used.lock().unwrap_or_else(|e| e.into_inner());
        *used -= 1;
        self.0.cv.notify_one();
    }
}

/// Seconds as an ffmpeg time argument.
pub fn ts(t: f64) -> String {
    format!("{:.6}", t.max(0.0))
}
