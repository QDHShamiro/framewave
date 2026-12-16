//! Small edit-friendly copies of big files (540p, short GOP) so the preview
//! stays smooth with 4K/8K footage. Exports always use the original files.

use std::hash::{DefaultHasher, Hash, Hasher};
use std::path::{Path, PathBuf};

use anyhow::{Context, Result, bail};

use crate::proc::{self, JobSlots};

pub const PROXY_HEIGHT: u32 = 540;

/// Where the proxy of `src` lives: `<project dir>/.framewave/proxies/<hash>.mp4`.
pub fn proxy_path(project_dir: &Path, src: &Path) -> PathBuf {
    let meta = std::fs::metadata(src).ok();
    let mut h = DefaultHasher::new();
    src.to_string_lossy().hash(&mut h);
    meta.as_ref().map(|m| m.len()).hash(&mut h);
    meta.and_then(|m| m.modified().ok()).hash(&mut h);
    project_dir
        .join(".framewave")
        .join("proxies")
        .join(format!("{:016x}.mp4", h.finish()))
}

/// True when a file is big enough that a proxy helps.
pub fn wants_proxy(info: &crate::MediaInfo) -> bool {
    info.has_video && !info.still && (info.height > 1080 || info.width > 1920 || info.fps > 60.0)
}

/// Creates the proxy if it doesn't exist yet. Waits for a free job slot, so
/// at most `FRAMEWAVE_JOBS` (default 2) run at once.
pub fn ensure_proxy(project_dir: &Path, src: &Path) -> Result<PathBuf> {
    let out = proxy_path(project_dir, src);
    if out.exists() {
        return Ok(out);
    }
    let dir = out.parent().context("bad proxy path")?;
    std::fs::create_dir_all(dir)?;
    let _slot = JobSlots::global().acquire();
    let tmp = out.with_extension("part.mp4");
    let mut cmd = proc::ffmpeg();
    cmd.args(["-y", "-hwaccel", "auto"]).arg("-i").arg(src);
    cmd.args([
        "-vf",
        &format!("scale=-2:'min({PROXY_HEIGHT},ih)'"),
        "-c:v",
        "libx264",
        "-preset",
        "veryfast",
    ]);
    cmd.args([
        "-crf", "23", "-g", "15", "-bf", "0", "-c:a", "aac", "-b:a", "128k", "-threads", "4",
    ]);
    cmd.arg(&tmp);
    let o = cmd.output().context("cannot start ffmpeg")?;
    if !o.status.success() {
        let _ = std::fs::remove_file(&tmp);
        bail!(
            "proxy failed for {}: {}",
            src.display(),
            String::from_utf8_lossy(&o.stderr).trim()
        );
    }
    std::fs::rename(&tmp, &out)?;
    Ok(out)
}
