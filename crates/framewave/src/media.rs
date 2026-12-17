//! Looking at and exporting a project: probe, frame, sheet, render, proxy.

use std::io::{IsTerminal, Write};
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Instant;

use anyhow::{Result, bail};
use clap::Args;
use fw_media::{Codec, EncodeOptions};
use fw_render::{ExportOptions, RenderOptions, Renderer};
use schemars::JsonSchema;
use serde::Deserialize;
use serde_json::{Value, json};

use crate::edit::ProxyArgs;
use crate::store::Doc;

/// Set by the MCP server: stdout belongs to the protocol, no progress bars.
pub static QUIET: AtomicBool = AtomicBool::new(false);

/// Facts about a media file: length, size, frame rate, codecs, audio.
#[derive(Debug, Args, Deserialize, JsonSchema)]
pub struct ProbeArgs {
    /// Video, audio or image file.
    pub file: PathBuf,
}

pub fn probe(a: ProbeArgs) -> Result<Value> {
    Ok(serde_json::to_value(fw_media::probe(&a.file)?)?)
}

/// Render one frame to a PNG to check the look of the edit. Through MCP the
/// picture is returned too.
#[derive(Debug, Args, Deserialize, JsonSchema)]
pub struct FrameArgs {
    /// Project file (`*.fw.json`).
    pub project: PathBuf,
    /// Timeline time in seconds.
    #[arg(long, default_value_t = 0.0)]
    #[serde(default)]
    pub at: f64,
    /// PNG to write (default: `<project>.frame.png` next to the project).
    #[arg(short, long)]
    pub out: Option<PathBuf>,
    /// Size factor, e.g. 0.5 for half size.
    #[arg(long)]
    pub scale: Option<f64>,
    /// Use 540p proxies when they exist (faster with 4K footage).
    #[arg(long)]
    #[serde(default)]
    pub proxies: bool,
}

fn side_file(doc: &Doc, tag: &str) -> PathBuf {
    let name = doc
        .path
        .file_name()
        .and_then(|f| f.to_str())
        .unwrap_or("project");
    let stem = name.trim_end_matches(".json").trim_end_matches(".fw");
    doc.base.join(format!("{stem}.{tag}"))
}

pub fn frame(a: FrameArgs) -> Result<Value> {
    let doc = Doc::open(&a.project)?;
    let out = a.out.unwrap_or_else(|| side_file(&doc, "frame.png"));
    let opts = RenderOptions {
        scale: a.scale.unwrap_or(1.0),
        proxies: a.proxies,
        ..Default::default()
    };
    let mut r = Renderer::new(&doc.base, opts)?;
    r.frame_png(&doc.project, a.at, &out)?;
    let (w, h) = r.canvas_size(&doc.project);
    Ok(
        json!({ "out": out.display().to_string(), "at": a.at, "width": w, "height": h, "warnings": r.warnings }),
    )
}

/// Contact sheet: small frames spread over the timeline in one PNG. The
/// fastest way to review a whole edit (one image instead of a video).
#[derive(Debug, Args, Deserialize, JsonSchema)]
pub struct SheetArgs {
    /// Project file (`*.fw.json`).
    pub project: PathBuf,
    /// Number of frames.
    #[arg(long, default_value_t = 8)]
    #[serde(default = "eight")]
    pub count: usize,
    /// Start of the part to show in seconds (default 0).
    #[arg(long)]
    pub from: Option<f64>,
    /// End of the part to show in seconds (default: the end).
    #[arg(long)]
    pub to: Option<f64>,
    /// Longest side of each small frame in pixels.
    #[arg(long, default_value_t = 360)]
    #[serde(default = "thumb")]
    pub size: u32,
    /// PNG to write (default: `<project>.sheet.png`).
    #[arg(short, long)]
    pub out: Option<PathBuf>,
}

fn eight() -> usize {
    8
}
fn thumb() -> u32 {
    360
}

pub fn sheet(a: SheetArgs) -> Result<Value> {
    let doc = Doc::open(&a.project)?;
    let p = &doc.project;
    let (from, to) = (
        a.from.unwrap_or(0.0).max(0.0),
        a.to.unwrap_or(p.duration()).min(p.duration()),
    );
    if to <= from {
        bail!("the timeline is empty (or from >= to)");
    }
    let count = a.count.clamp(1, 48);
    let long = p.settings.width.max(p.settings.height) as f64;
    let scale = (a.size.clamp(64, 1080) as f64 / long).min(1.0);
    let mut r = Renderer::new(
        &doc.base,
        RenderOptions {
            scale,
            proxies: true,
            ..Default::default()
        },
    )?;
    let times: Vec<f64> = (0..count)
        .map(|i| fw_ai::round(from + (to - from) * (i as f64 + 0.5) / count as f64))
        .collect();
    let max_cols = if p.settings.height > p.settings.width {
        6
    } else {
        4
    };
    let rows = count.div_ceil(max_cols);
    let cols = count.div_ceil(rows);
    let (tw, th) = r.canvas_size(p);
    let gap = 4u32;
    let (sw, sh) = (
        cols as u32 * (tw + gap) + gap,
        rows as u32 * (th + gap) + gap,
    );
    let mut img = vec![0u8; (sw * sh * 4) as usize];
    for px in img.as_chunks_mut::<4>().0 {
        *px = [24, 24, 28, 255];
    }
    for (i, &t) in times.iter().enumerate() {
        let (w, h, rgba) = r.frame_rgba(p, t)?;
        let (ox, oy) = (
            gap + (i % cols) as u32 * (tw + gap),
            gap + (i / cols) as u32 * (th + gap),
        );
        for y in 0..h.min(th) {
            let src = &rgba[(y * w * 4) as usize..((y * w + w.min(tw)) * 4) as usize];
            let at = (((oy + y) * sw + ox) * 4) as usize;
            img[at..at + src.len()].copy_from_slice(src);
        }
    }
    let out = a.out.unwrap_or_else(|| side_file(&doc, "sheet.png"));
    fw_render::write_png(&out, sw, sh, &img)?;
    Ok(json!({
        "out": out.display().to_string(),
        "times": times,
        "grid": format!("{cols}x{rows}, left to right, top to bottom"),
        "warnings": r.warnings,
    }))
}

#[derive(Debug, Clone, Copy, clap::ValueEnum, Deserialize, JsonSchema)]
#[serde(rename_all = "lowercase")]
pub enum CodecArg {
    H264,
    Hevc,
    Av1,
    Vp9,
    Prores,
}

/// Export the project to a video file. Uses the GPU for the picture and the
/// hardware encoder when it works. Returns speed and settings used.
#[derive(Debug, Args, Deserialize, JsonSchema)]
pub struct RenderArgs {
    /// Project file (`*.fw.json`).
    pub project: PathBuf,
    /// Output file: .mp4, .mov, .mkv or .webm (default `<project>.mp4`).
    #[arg(short, long)]
    pub out: Option<PathBuf>,
    /// Default: h264 (vp9 for .webm).
    #[arg(long)]
    pub codec: Option<CodecArg>,
    /// 0 = best .. 51 = smallest; 18-23 is good.
    #[arg(long)]
    pub quality: Option<u8>,
    /// Start of the part to export in seconds.
    #[arg(long)]
    pub from: Option<f64>,
    /// End of the part to export in seconds.
    #[arg(long)]
    pub to: Option<f64>,
    /// Size factor, e.g. 0.5 for a quick draft.
    #[arg(long)]
    pub scale: Option<f64>,
    /// Never use the GPU encoder.
    #[arg(long)]
    #[serde(default)]
    pub no_hardware: bool,
    /// Master the soundtrack to this loudness in LUFS (EBU R128): -10.5
    /// for social video, -14 for YouTube; 0 = off. Overrides the project.
    #[arg(long)]
    pub loudness: Option<f64>,
    /// True-peak ceiling in dBTP for loudness mastering (default -1.5).
    #[arg(long)]
    pub true_peak: Option<f64>,
}

pub fn render(a: RenderArgs) -> Result<Value> {
    let mut doc = Doc::open(&a.project)?;
    if a.loudness.is_some() || a.true_peak.is_some() {
        // Checked like set_settings, but only for this export.
        let op = fw_core::Op::SetSettings {
            width: None,
            height: None,
            fps: None,
            background: None,
            motion_blur: None,
            shutter_angle: None,
            blur_samples: None,
            loudness: a.loudness,
            true_peak: a.true_peak,
        };
        fw_core::ops::apply(&mut doc.project, &op)?;
    }
    let out = a.out.unwrap_or_else(|| side_file(&doc, "mp4"));
    let webm = out
        .extension()
        .is_some_and(|e| e.eq_ignore_ascii_case("webm"));
    let codec = match a.codec {
        Some(CodecArg::H264) => Codec::H264,
        Some(CodecArg::Hevc) => Codec::Hevc,
        Some(CodecArg::Av1) => Codec::Av1,
        Some(CodecArg::Vp9) => Codec::Vp9,
        Some(CodecArg::Prores) => Codec::Prores,
        None if webm => Codec::Vp9,
        None => Codec::H264,
    };
    if webm != (codec == Codec::Vp9) {
        bail!(".webm files need codec vp9 (and vp9 needs .webm)");
    }
    let mut encode = EncodeOptions {
        codec,
        hardware: !a.no_hardware,
        ..Default::default()
    };
    if let Some(q) = a.quality {
        encode.quality = q.min(51);
    }
    let opts = ExportOptions {
        encode,
        from: a.from.unwrap_or(0.0),
        to: a.to,
        scale: a.scale.unwrap_or(1.0),
    };
    let show = !QUIET.load(Ordering::Relaxed) && std::io::stderr().is_terminal();
    let started = Instant::now();
    let mut last = 0.0;
    let report = fw_render::export(&doc.project, &doc.base, &out, &opts, &mut |done, total| {
        let secs = started.elapsed().as_secs_f64();
        if show && (secs - last > 0.25 || done == total) {
            last = secs;
            let pct = done as f64 / total.max(1) as f64 * 100.0;
            let _ = write!(
                std::io::stderr(),
                "\rrender {pct:5.1}%  {done}/{total} frames  {secs:.1}s "
            );
            let _ = std::io::stderr().flush();
        }
        true
    })?;
    if show {
        eprintln!();
    }
    Ok(serde_json::to_value(report)?)
}

/// Make 540p edit copies of big (4K+, high fps) files so preview and
/// sheet stay fast. Exports always use the original files.
pub fn proxy(a: ProxyArgs) -> Result<Value> {
    let doc = Doc::open(&a.project)?;
    let mut srcs: Vec<String> = doc
        .project
        .tracks
        .iter()
        .flat_map(|t| &t.clips)
        .filter_map(|c| c.src.clone())
        .collect();
    srcs.sort();
    srcs.dedup();
    let jobs: Vec<_> = srcs
        .into_iter()
        .map(|s| {
            let base = doc.base.clone();
            std::thread::spawn(move || {
                let path = fw_media::resolve(&base, &s);
                let info = fw_media::probe(&path).ok();
                if !info.as_ref().is_some_and(fw_media::proxy::wants_proxy) {
                    return json!({ "src": s, "proxy": null, "reason": "small enough" });
                }
                match fw_media::proxy::ensure_proxy(&base, &path) {
                    Ok(p) => json!({ "src": s, "proxy": p.display().to_string() }),
                    Err(e) => json!({ "src": s, "error": format!("{e:#}") }),
                }
            })
        })
        .collect();
    let list: Vec<Value> = jobs
        .into_iter()
        .map(|j| j.join().unwrap_or(json!({ "error": "proxy job crashed" })))
        .collect();
    Ok(json!({ "files": list }))
}
