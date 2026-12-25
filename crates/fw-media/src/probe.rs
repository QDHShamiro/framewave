use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::{Mutex, OnceLock};
use std::time::SystemTime;

use anyhow::{Context, Result, bail};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

use crate::proc;

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct MediaInfo {
    pub path: String,
    /// Seconds (0 for still images).
    pub duration: f64,
    pub has_video: bool,
    pub has_audio: bool,
    /// True for photos and other single pictures.
    pub still: bool,
    /// Display size after rotation.
    pub width: u32,
    pub height: u32,
    pub fps: f64,
    /// Frame rate as ffmpeg writes it, e.g. `30000/1001`.
    pub fps_exact: String,
    pub video_codec: Option<String>,
    pub audio_codec: Option<String>,
    pub sample_rate: u32,
    pub channels: u32,
    pub pix_fmt: Option<String>,
    pub bit_rate: u64,
    pub size_bytes: u64,
}

const IMAGE_EXT: &[&str] = &["png", "jpg", "jpeg", "webp", "bmp", "tif", "tiff", "gif"];

pub fn is_image_path(p: &Path) -> bool {
    p.extension()
        .and_then(|e| e.to_str())
        .is_some_and(|e| IMAGE_EXT.contains(&e.to_ascii_lowercase().as_str()))
}

type Cache = Mutex<HashMap<PathBuf, (SystemTime, u64, MediaInfo)>>;

fn cache() -> &'static Cache {
    static C: OnceLock<Cache> = OnceLock::new();
    C.get_or_init(Default::default)
}

/// Reads stream info with ffprobe (SVGs are read directly). Cached per file
/// (path + mtime + size).
pub fn probe(path: &Path) -> Result<MediaInfo> {
    let meta = std::fs::metadata(path)
        .with_context(|| format!("media file not found: {}", path.display()))?;
    if crate::html::is_html_path(path) {
        // Drawn by a browser at the canvas size; it has no length of its own.
        return Ok(MediaInfo {
            path: path.display().to_string(),
            duration: 0.0,
            has_video: true,
            has_audio: false,
            still: true,
            width: 0,
            height: 0,
            fps: 0.0,
            fps_exact: String::new(),
            video_codec: Some("html".into()),
            audio_codec: None,
            sample_rate: 0,
            channels: 0,
            pix_fmt: None,
            bit_rate: 0,
            size_bytes: meta.len(),
        });
    }
    let mtime = meta.modified().unwrap_or(SystemTime::UNIX_EPOCH);
    let key = path.to_path_buf();
    if let Some((m, s, info)) = cache().lock().unwrap_or_else(|e| e.into_inner()).get(&key)
        && *m == mtime
        && *s == meta.len()
    {
        return Ok(info.clone());
    }
    let info = if crate::svg::is_svg_path(path) {
        crate::svg::probe(path, meta.len())?
    } else {
        ffprobe(path, meta.len())?
    };
    cache()
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .insert(key, (mtime, meta.len(), info.clone()));
    Ok(info)
}

fn ffprobe(path: &Path, size: u64) -> Result<MediaInfo> {
    let out = proc::ffprobe()
        .args(["-print_format", "json", "-show_format", "-show_streams"])
        .arg(path)
        .output()
        .context("ffprobe is not installed or not on PATH (set FRAMEWAVE_FFMPEG)")?;
    if !out.status.success() {
        bail!(
            "ffprobe cannot read {}: {}",
            path.display(),
            String::from_utf8_lossy(&out.stderr).trim()
        );
    }
    let v: serde_json::Value = serde_json::from_slice(&out.stdout)?;
    parse(path, &v, size)
}

fn num(v: &serde_json::Value) -> Option<f64> {
    match v {
        serde_json::Value::String(s) => s.parse().ok(),
        serde_json::Value::Number(n) => n.as_f64(),
        _ => None,
    }
}

fn rate(s: &str) -> Option<f64> {
    let (a, b) = s.split_once('/')?;
    let (a, b): (f64, f64) = (a.parse().ok()?, b.parse().ok()?);
    (b > 0.0 && a > 0.0).then_some(a / b)
}

pub fn parse(path: &Path, v: &serde_json::Value, size: u64) -> Result<MediaInfo> {
    let streams = v["streams"].as_array().cloned().unwrap_or_default();
    let video = streams.iter().find(|s| {
        s["codec_type"] == "video" && s["disposition"]["attached_pic"].as_i64() != Some(1)
    });
    let audio = streams.iter().find(|s| s["codec_type"] == "audio");
    if video.is_none() && audio.is_none() {
        bail!("{} has no video or audio stream", path.display());
    }
    let format_duration = num(&v["format"]["duration"]).unwrap_or(0.0);
    let mut info = MediaInfo {
        path: path.display().to_string(),
        duration: format_duration,
        has_video: video.is_some(),
        has_audio: audio.is_some(),
        still: false,
        width: 0,
        height: 0,
        fps: 0.0,
        fps_exact: String::new(),
        video_codec: None,
        audio_codec: None,
        sample_rate: 0,
        channels: 0,
        pix_fmt: None,
        bit_rate: num(&v["format"]["bit_rate"]).unwrap_or(0.0) as u64,
        size_bytes: size,
    };
    if let Some(s) = video {
        let mut w = s["width"].as_u64().unwrap_or(0) as u32;
        let mut h = s["height"].as_u64().unwrap_or(0) as u32;
        let rot = rotation(s);
        if rot % 180 != 0 {
            std::mem::swap(&mut w, &mut h);
        }
        info.width = w;
        info.height = h;
        info.video_codec = s["codec_name"].as_str().map(Into::into);
        info.pix_fmt = s["pix_fmt"].as_str().map(Into::into);
        let avg = s["avg_frame_rate"].as_str().unwrap_or("0/0");
        let real = s["r_frame_rate"].as_str().unwrap_or("0/0");
        let (exact, fps) = match (rate(avg), rate(real)) {
            (Some(a), _) if a <= 240.0 => (avg.to_string(), a),
            (_, Some(r)) if r <= 240.0 => (real.to_string(), r),
            _ => ("30".to_string(), 30.0),
        };
        info.fps = fps;
        info.fps_exact = exact;
        let frames = s["nb_frames"].as_str().and_then(|n| n.parse::<u64>().ok());
        let fmt = v["format"]["format_name"].as_str().unwrap_or("");
        info.still = is_image_path(path) && frames.unwrap_or(1) <= 1
            || fmt.ends_with("_pipe") && !fmt.contains("gif")
            || fmt == "image2";
        if info.duration == 0.0 {
            info.duration = num(&s["duration"]).unwrap_or(0.0);
        }
    }
    if let Some(s) = audio {
        info.audio_codec = s["codec_name"].as_str().map(Into::into);
        info.sample_rate = num(&s["sample_rate"]).unwrap_or(0.0) as u32;
        info.channels = s["channels"].as_u64().unwrap_or(0) as u32;
    }
    if info.still {
        info.duration = 0.0;
        info.has_audio = false;
    }
    Ok(info)
}

fn rotation(s: &serde_json::Value) -> i64 {
    if let Some(sd) = s["side_data_list"].as_array() {
        for d in sd {
            if let Some(r) = num(&d["rotation"]) {
                return (r.round() as i64).rem_euclid(360);
            }
        }
    }
    num(&s["tags"]["rotate"])
        .map(|r| (r.round() as i64).rem_euclid(360))
        .unwrap_or(0)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_phone_video() {
        let v = serde_json::json!({
            "streams": [
                {"codec_type":"video","codec_name":"hevc","width":1920,"height":1080,"avg_frame_rate":"30000/1001",
                 "r_frame_rate":"30/1","pix_fmt":"yuv420p10le","nb_frames":"300",
                 "side_data_list":[{"rotation":-90}]},
                {"codec_type":"audio","codec_name":"aac","sample_rate":"48000","channels":2}
            ],
            "format": {"duration":"10.01","bit_rate":"20000000","format_name":"mov,mp4,m4a,3gp,3g2,mj2"}
        });
        let i = parse(Path::new("a.mov"), &v, 1).unwrap();
        assert_eq!((i.width, i.height), (1080, 1920));
        assert!((i.fps - 29.97).abs() < 0.01);
        assert!(i.has_audio && !i.still);
    }

    #[test]
    fn parses_image() {
        let v = serde_json::json!({
            "streams": [{"codec_type":"video","codec_name":"png","width":800,"height":600,"avg_frame_rate":"0/0","r_frame_rate":"25/1"}],
            "format": {"format_name":"png_pipe"}
        });
        let i = parse(Path::new("a.png"), &v, 1).unwrap();
        assert!(i.still);
        assert_eq!(i.duration, 0.0);
    }
}
