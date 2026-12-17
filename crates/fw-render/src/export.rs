//! Export: GPU frames → encoder, audio mixed in parallel, then one fast
//! lossless remux into the final file.

use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Instant;

use anyhow::{Context, Result, bail};
use fw_core::{Level, Project};
use fw_media::{EncodeOptions, Encoder, MasterReport, Mixer, proc};
use serde::Serialize;

use crate::{RenderOptions, Renderer};

#[derive(Debug, Clone)]
pub struct ExportOptions {
    pub encode: EncodeOptions,
    /// Only export this part of the timeline (seconds).
    pub from: f64,
    pub to: Option<f64>,
    /// Output scale (0.5 = half size).
    pub scale: f64,
}

impl Default for ExportOptions {
    fn default() -> Self {
        ExportOptions {
            encode: EncodeOptions::default(),
            from: 0.0,
            to: None,
            scale: 1.0,
        }
    }
}

#[derive(Debug, Clone, Serialize)]
pub struct ExportReport {
    pub output: String,
    pub frames: u64,
    pub width: u32,
    pub height: u32,
    pub duration: f64,
    pub seconds: f64,
    /// Rendered frames per second.
    pub fps: f64,
    /// > 1 means faster than real time.
    pub realtime: f64,
    pub encoder: String,
    pub gpu: String,
    pub audio: bool,
    /// Loudness mastering of the soundtrack, when the project sets a target.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub loudness: Option<MasterReport>,
    pub warnings: Vec<String>,
}

fn tmp_name(out: &Path, tag: &str, ext: &str) -> PathBuf {
    let stem = out.file_stem().and_then(|s| s.to_str()).unwrap_or("out");
    out.with_file_name(format!(".{stem}.fw-{tag}.{ext}"))
}

struct Cleanup(Vec<PathBuf>);
impl Drop for Cleanup {
    fn drop(&mut self) {
        for p in &self.0 {
            let _ = std::fs::remove_file(p);
        }
    }
}

/// Renders `project` to `out`. `progress(done, total)` returns false to cancel.
pub fn export(
    project: &Project,
    base: &Path,
    out: &Path,
    opts: &ExportOptions,
    progress: &mut dyn FnMut(u64, u64) -> bool,
) -> Result<ExportReport> {
    let errors: Vec<String> = fw_core::validate(project)
        .into_iter()
        .filter(|i| i.level == Level::Error)
        .map(|i| i.message)
        .collect();
    if !errors.is_empty() {
        bail!("project has errors:\n- {}", errors.join("\n- "));
    }
    let started = Instant::now();
    let fps = project.settings.fps;
    let end = opts
        .to
        .unwrap_or_else(|| project.duration())
        .min(project.duration());
    let from = opts.from.clamp(0.0, end);
    let total = ((end - from) * fps).round().max(0.0) as u64;
    if total == 0 {
        bail!("nothing to export: the timeline is empty");
    }
    if let Some(dir) = out.parent().filter(|d| !d.as_os_str().is_empty()) {
        std::fs::create_dir_all(dir)?;
    }
    let ext = out
        .extension()
        .and_then(|e| e.to_str())
        .unwrap_or("mp4")
        .to_ascii_lowercase();
    let webm = ext == "webm";
    let video_tmp = tmp_name(out, "video", if webm { "webm" } else { "mkv" });
    let audio_tmp = tmp_name(out, "audio", if webm { "opus" } else { "m4a" });
    let _cleanup = Cleanup(vec![video_tmp.clone(), audio_tmp.clone()]);

    let cancel = Arc::new(AtomicBool::new(false));
    let audio_job = {
        let mut mixer = Mixer::new(project, base)?;
        mixer.seek(from);
        mixer.set_end(end);
        let cancel = cancel.clone();
        let path = audio_tmp.clone();
        std::thread::Builder::new()
            .name("fw-audio".into())
            .spawn(move || mixer.mixdown(&path, &|| cancel.load(Ordering::Relaxed)))?
    };

    let mut renderer = Renderer::new(
        base,
        RenderOptions {
            scale: opts.scale,
            proxies: false,
            lookahead: 1.0,
        },
    )?;
    let (w, h) = renderer.canvas_size(project);
    let mut enc_opts = opts.encode.clone();
    enc_opts.audio = None;
    let encoder = Encoder::spawn(&video_tmp, w, h, fps, &enc_opts)?;
    let encoder_name = encoder.encoder.clone();
    let (tx, rx) = crossbeam_channel::bounded::<Vec<u8>>(4);
    let writer = std::thread::Builder::new().name("fw-encode".into()).spawn(
        move || -> Result<PathBuf> {
            let mut encoder = encoder;
            for frame in rx {
                encoder.write_frame(&frame)?;
            }
            encoder.finish()
        },
    )?;

    let mut result = Ok(());
    for k in 0..total {
        if !progress(k, total) {
            result = Err(anyhow::anyhow!("cancelled"));
            break;
        }
        let t = from + k as f64 / fps;
        match renderer.frame_i420(project, t) {
            Ok(frame) => {
                if tx.send(frame).is_err() {
                    break;
                }
            }
            Err(e) => {
                result = Err(e.context(format!("frame {k} at {t:.3}s")));
                break;
            }
        }
    }
    drop(tx);
    if result.is_err() {
        cancel.store(true, Ordering::Relaxed);
    }
    let video = writer
        .join()
        .map_err(|_| anyhow::anyhow!("encoder thread crashed"))?;
    let audio = audio_job
        .join()
        .map_err(|_| anyhow::anyhow!("audio thread crashed"))?;
    result?;
    let video = video?;
    let audio = audio.context("audio mix failed")?;
    progress(total, total);

    let mut cmd = proc::ffmpeg();
    cmd.arg("-y").arg("-i").arg(&video);
    if let Some(a) = &audio {
        cmd.arg("-i")
            .arg(&a.path)
            .args(["-map", "0:v:0", "-map", "1:a:0", "-shortest"]);
    }
    cmd.args(["-c", "copy"]);
    if matches!(ext.as_str(), "mp4" | "mov" | "m4v") {
        cmd.args(["-movflags", "+faststart"]);
    }
    let o = cmd.arg(out).output().context("cannot start ffmpeg")?;
    if !o.status.success() {
        bail!(
            "final mux failed: {}",
            String::from_utf8_lossy(&o.stderr).trim()
        );
    }
    let secs = started.elapsed().as_secs_f64();
    let duration = end - from;
    Ok(ExportReport {
        output: out.display().to_string(),
        frames: total,
        width: w,
        height: h,
        duration,
        seconds: secs,
        fps: total as f64 / secs.max(1e-9),
        realtime: duration / secs.max(1e-9),
        encoder: encoder_name,
        gpu: format!("{} ({})", renderer.gpu.adapter, renderer.gpu.backend),
        audio: audio.is_some(),
        loudness: audio.and_then(|a| a.master),
        warnings: renderer.warnings.into_iter().collect(),
    })
}
