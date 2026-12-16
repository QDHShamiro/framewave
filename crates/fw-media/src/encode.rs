//! Encoding raw I420 frames to a video file through an ffmpeg pipe.

use std::collections::HashMap;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::process::{Child, ChildStdin, Stdio};
use std::sync::{Mutex, OnceLock};
use std::thread::JoinHandle;

use anyhow::{Context, Result, bail};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

use crate::proc;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum Codec {
    #[default]
    H264,
    Hevc,
    Av1,
    /// WebM (VP9 + Opus).
    Vp9,
    /// ProRes 422 HQ for further editing.
    Prores,
}

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
pub struct EncodeOptions {
    #[serde(default)]
    pub codec: Codec,
    /// 0 (best) .. 51 (smallest). Around 18-23 looks great for social media.
    #[serde(default = "default_quality")]
    pub quality: u8,
    /// Use the GPU encoder (NVENC, Quick Sync, AMF) when it works.
    #[serde(default = "default_true")]
    pub hardware: bool,
    /// Audio file to mux in (already encoded, copied as is).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub audio: Option<PathBuf>,
}

fn default_quality() -> u8 {
    20
}
fn default_true() -> bool {
    true
}

impl Default for EncodeOptions {
    fn default() -> Self {
        EncodeOptions {
            codec: Codec::H264,
            quality: 20,
            hardware: true,
            audio: None,
        }
    }
}

/// Frame rate as ffmpeg likes it: `30`, `30000/1001`, or a decimal.
pub fn fps_str(f: f64) -> String {
    if (f - f.round()).abs() < 1e-6 {
        return format!("{}", f.round() as i64);
    }
    let ntsc = f * 1001.0 / 1000.0;
    if (ntsc - ntsc.round()).abs() < 1e-3 {
        return format!("{}/1001", ntsc.round() as i64 * 1000);
    }
    format!("{f:.6}")
}

/// Names of encoders this ffmpeg build has.
pub fn encoders() -> &'static Vec<String> {
    static E: OnceLock<Vec<String>> = OnceLock::new();
    E.get_or_init(|| {
        let out = proc::ffmpeg().arg("-encoders").output();
        let Ok(out) = out else { return Vec::new() };
        String::from_utf8_lossy(&out.stdout)
            .lines()
            .filter_map(|l| {
                let mut it = l.split_whitespace();
                let flags = it.next()?;
                (flags.len() == 6 && (flags.starts_with('V') || flags.starts_with('A')))
                    .then(|| it.next().map(String::from))?
            })
            .collect()
    })
}

/// True when this encoder really works on this PC (a build can list NVENC
/// without a matching GPU). Checked once with a tiny test encode.
pub fn encoder_works(name: &str) -> bool {
    static CACHE: OnceLock<Mutex<HashMap<String, bool>>> = OnceLock::new();
    let cache = CACHE.get_or_init(Default::default);
    if let Some(v) = cache.lock().unwrap_or_else(|e| e.into_inner()).get(name) {
        return *v;
    }
    let ok = encoders().iter().any(|e| e == name)
        && proc::ffmpeg()
            .args([
                "-f",
                "lavfi",
                "-i",
                "color=c=black:s=256x144:r=30:d=0.2",
                "-c:v",
                name,
                "-f",
                "null",
                "-",
            ])
            .output()
            .is_ok_and(|o| o.status.success());
    cache
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .insert(name.to_string(), ok);
    ok
}

/// Picks the encoder and its arguments.
pub fn video_args(opts: &EncodeOptions) -> (String, Vec<String>) {
    let q = opts.quality.min(51).to_string();
    let hw: &[&str] = match opts.codec {
        Codec::H264 => &["h264_nvenc", "h264_qsv", "h264_amf"],
        Codec::Hevc => &["hevc_nvenc", "hevc_qsv", "hevc_amf"],
        Codec::Av1 => &["av1_nvenc", "av1_qsv", "av1_amf"],
        _ => &[],
    };
    if opts.hardware && std::env::var("FRAMEWAVE_NO_HW_ENCODE").is_err() {
        for name in hw {
            if encoder_works(name) {
                let args: Vec<&str> = if name.ends_with("_nvenc") {
                    vec![
                        "-preset",
                        "p5",
                        "-tune",
                        "hq",
                        "-rc",
                        "vbr",
                        "-cq",
                        &q,
                        "-b:v",
                        "0",
                        "-spatial-aq",
                        "1",
                    ]
                } else if name.ends_with("_qsv") {
                    vec!["-preset", "medium", "-global_quality", &q]
                } else {
                    vec![
                        "-quality", "quality", "-rc", "cqp", "-qp_i", &q, "-qp_p", &q,
                    ]
                };
                return (
                    name.to_string(),
                    args.into_iter().map(String::from).collect(),
                );
            }
        }
    }
    let (name, args): (&str, Vec<&str>) = match opts.codec {
        Codec::H264 => ("libx264", vec!["-preset", "fast", "-crf", &q]),
        Codec::Hevc => (
            "libx265",
            vec!["-preset", "fast", "-crf", &q, "-tag:v", "hvc1"],
        ),
        Codec::Av1 => ("libsvtav1", vec!["-preset", "8", "-crf", &q]),
        Codec::Vp9 => (
            "libvpx-vp9",
            vec![
                "-crf",
                &q,
                "-b:v",
                "0",
                "-row-mt",
                "1",
                "-deadline",
                "good",
                "-cpu-used",
                "4",
            ],
        ),
        Codec::Prores => ("prores_ks", vec!["-profile:v", "3"]),
    };
    (
        name.to_string(),
        args.into_iter().map(String::from).collect(),
    )
}

/// Sends raw I420 frames to ffmpeg, which encodes and muxes them.
pub struct Encoder {
    child: Child,
    stdin: Option<ChildStdin>,
    err: Option<JoinHandle<String>>,
    frame_len: usize,
    pub frames: u64,
    pub encoder: String,
    out: PathBuf,
}

impl Encoder {
    pub fn spawn(
        out: &Path,
        width: u32,
        height: u32,
        fps: f64,
        opts: &EncodeOptions,
    ) -> Result<Encoder> {
        if width % 2 == 1 || height % 2 == 1 {
            bail!("video size must be even, got {width}x{height}");
        }
        let (name, vargs) = video_args(opts);
        let mut cmd = proc::ffmpeg();
        cmd.args([
            "-y",
            "-f",
            "rawvideo",
            "-pix_fmt",
            "yuv420p",
            "-s",
            &format!("{width}x{height}"),
        ]);
        cmd.args([
            "-r",
            &fps_str(fps),
            "-color_range",
            "tv",
            "-colorspace",
            "bt709",
        ]);
        cmd.args([
            "-color_primaries",
            "bt709",
            "-color_trc",
            "bt709",
            "-i",
            "-",
        ]);
        if let Some(a) = &opts.audio {
            cmd.arg("-i").arg(a);
        }
        cmd.args(["-map", "0:v:0"]);
        if opts.audio.is_some() {
            cmd.args(["-map", "1:a:0"]);
        }
        cmd.args(["-c:v", &name]);
        cmd.args(&vargs);
        let pix = if opts.codec == Codec::Prores {
            "yuv422p10le"
        } else {
            "yuv420p"
        };
        cmd.args([
            "-pix_fmt",
            pix,
            "-colorspace",
            "bt709",
            "-color_primaries",
            "bt709",
            "-color_trc",
            "bt709",
        ]);
        if opts.audio.is_some() {
            let webm = out
                .extension()
                .is_some_and(|e| e.eq_ignore_ascii_case("webm"));
            if webm {
                cmd.args(["-c:a", "libopus", "-b:a", "160k"]);
            } else {
                cmd.args(["-c:a", "copy"]);
            }
        }
        let ext = out
            .extension()
            .and_then(|e| e.to_str())
            .unwrap_or("")
            .to_ascii_lowercase();
        if ext == "mp4" || ext == "mov" || ext == "m4v" {
            cmd.args(["-movflags", "+faststart"]);
        }
        cmd.arg(out);
        cmd.stdin(Stdio::piped());
        let mut child = cmd
            .spawn()
            .context("cannot start ffmpeg (is it installed?)")?;
        let err = Some(proc::drain_stderr(child.stderr.take()));
        let stdin = child.stdin.take();
        Ok(Encoder {
            child,
            stdin,
            err,
            frame_len: crate::decode::frame_len(width, height, crate::decode::PixelFormat::I420),
            frames: 0,
            encoder: name,
            out: out.to_path_buf(),
        })
    }

    pub fn write_frame(&mut self, i420: &[u8]) -> Result<()> {
        if i420.len() != self.frame_len {
            bail!(
                "frame has {} bytes, expected {}",
                i420.len(),
                self.frame_len
            );
        }
        let Some(stdin) = self.stdin.as_mut() else {
            bail!("encoder already finished")
        };
        if let Err(e) = stdin.write_all(i420) {
            let msg = self.fail_message();
            bail!("encoder stopped ({e}): {msg}");
        }
        self.frames += 1;
        Ok(())
    }

    fn fail_message(&mut self) -> String {
        self.stdin = None;
        let _ = self.child.wait();
        self.err
            .take()
            .and_then(|e| e.join().ok())
            .unwrap_or_default()
    }

    pub fn finish(mut self) -> Result<PathBuf> {
        self.stdin = None;
        let status = self.child.wait()?;
        let msg = self
            .err
            .take()
            .and_then(|e| e.join().ok())
            .unwrap_or_default();
        if !status.success() {
            bail!("ffmpeg failed to write {}: {msg}", self.out.display());
        }
        Ok(self.out.clone())
    }
}

impl Drop for Encoder {
    fn drop(&mut self) {
        if self.stdin.is_some() {
            // Dropped without finish (error or cancel): stop ffmpeg.
            self.stdin = None;
            proc::kill(&mut self.child);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::fps_str;

    #[test]
    fn fps_strings() {
        assert_eq!(fps_str(30.0), "30");
        assert_eq!(fps_str(29.97002997), "30000/1001");
        assert_eq!(fps_str(23.976), "24000/1001");
        assert_eq!(fps_str(12.5), "12.500000");
    }
}
