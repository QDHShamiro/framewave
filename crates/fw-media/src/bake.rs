//! Bakes the heavy, temporal `enhance` steps (denoise, stabilise, new
//! frames, audio clean-up) into a new file with ffmpeg, once:
//! `<project dir>/.framewave/enhanced/<hash>.mkv`. The same source, range
//! and steps give the same hash, so a second run reuses the file.

use std::ffi::OsString;
use std::path::{Path, PathBuf};
use std::sync::OnceLock;
use std::time::{Instant, UNIX_EPOCH};

use anyhow::{Context, Result, bail};

use crate::encode::encoders;
use crate::probe::MediaInfo;
use crate::proc;

/// Part of every hash: bump it when filters or encoder settings change so
/// old bakes are not reused.
const VERSION: &str = "enhance-bake-3";
/// Seconds of source kept before and after the used range, so small trims
/// still fit in the baked copy.
pub const HANDLE: f64 = 1.0;
/// Encoder settings of the baked video: visually lossless H.264.
const VIDEO_CODEC: [&str; 8] = [
    "-c:v", "libx264", "-crf", "14", "-preset", "fast", "-pix_fmt", "yuv420p",
];

mod steps;
pub use steps::*;

/// The source range to bake for a clip that uses `start..end` of a file
/// `duration` long: 1 s handles, the start on a frame of `fps` so every
/// frame keeps its time.
pub fn range(start: f64, end: f64, duration: f64, fps: f64) -> (f64, f64) {
    let fps = if fps > 0.0 { fps } else { 30.0 };
    let from = ((start - HANDLE).max(0.0) * fps + 1e-6).floor() / fps;
    let mut to = end + HANDLE;
    if duration > 0.0 {
        to = to.min(duration);
    }
    (from, to.max(from + 1.0 / fps))
}

/// The offset `o` with `local + o == orig` exactly in f64, so `enhance
/// --off` gives back the original `in` to the last bit.
pub fn exact_offset(orig: f64, local: f64) -> f64 {
    let mut o = orig - local;
    for _ in 0..16 {
        let s = local + o;
        if s == orig {
            break;
        }
        o = if s < orig { o.next_up() } else { o.next_down() };
    }
    o
}

/// Cache key: the source (path, size, modified time), range, steps and
/// encoder settings, as 16 hex digits (FNV-1a, stable across builds).
pub fn hash(src: &Path, from: f64, to: f64, steps: &BakeSteps) -> String {
    let meta = std::fs::metadata(src).ok();
    let size = meta.as_ref().map_or(0, |m| m.len());
    let mtime = meta
        .and_then(|m| m.modified().ok())
        .and_then(|t| t.duration_since(UNIX_EPOCH).ok())
        .map_or(0, |d| d.as_nanos());
    let key = format!(
        "{VERSION}|{}|{size}|{mtime}|{from:.6}|{to:.6}|{}|{}",
        src.display(),
        serde_json::to_string(steps).unwrap_or_default(),
        VIDEO_CODEC.join(" ")
    );
    let mut h: u64 = 0xcbf2_9ce4_8422_2325;
    for b in key.bytes() {
        h ^= b as u64;
        h = h.wrapping_mul(0x0100_0000_01b3);
    }
    format!("{h:016x}")
}

/// A baked copy.
#[derive(Debug, Clone)]
pub struct Baked {
    pub path: PathBuf,
    pub hash: String,
    /// True when an earlier bake with the same hash was reused.
    pub reused: bool,
    /// Seconds the bake took (0 when reused).
    pub seconds: f64,
}

/// Bakes `from..to` of `src` with `steps` into `dir/<hash>.mkv`, or reuses
/// that file when it is already there. Video is H.264 at crf 14, audio is
/// FLAC; timestamps start at 0.
pub fn bake(
    src: &Path,
    info: &MediaInfo,
    (from, to): (f64, f64),
    steps: &BakeSteps,
    dir: &Path,
) -> Result<Baked> {
    let src = std::path::absolute(src).unwrap_or_else(|_| src.to_path_buf());
    let hash = hash(&src, from, to, steps);
    let out = dir.join(format!("{hash}.mkv"));
    if out.is_file() {
        return Ok(Baked {
            path: out,
            hash,
            reused: true,
            seconds: 0.0,
        });
    }
    check_tools(steps, info)?;
    std::fs::create_dir_all(dir).with_context(|| format!("cannot create {}", dir.display()))?;
    let _slot = proc::JobSlots::global().acquire();
    let t0 = Instant::now();
    let trf = format!("{hash}.trf");
    let len = to - from;
    let video = info.has_video && steps.has_video();
    let stab = (video && steps.stabilize).then(|| {
        if has_filter("vidstabdetect") {
            Stabilizer::Vidstab
        } else {
            Stabilizer::Deshake
        }
    });
    if stab == Some(Stabilizer::Vidstab) {
        let mut cmd = input(&src, from, len);
        cmd.args(["-map", "0:v:0", "-vf", &detect_filter(steps, &trf)]);
        cmd.args(["-f", "null", "-"]).current_dir(dir);
        run(cmd, "find the camera motion (vidstabdetect)")?;
    }
    let mut af = if info.has_audio {
        steps.audio.filters()
    } else {
        Vec::new()
    };
    let mut loud = false;
    if let Some(target) = steps.loudness.filter(|_| info.has_audio)
        && let Some(m) = measure_loudness(&src, from, len, &af)?
    {
        af.push(loudnorm_filter(target, &m));
        loud = true;
    }
    let vf = if video {
        video_filters(steps, stab, &trf, info.fps, (info.width, info.height))
    } else {
        Vec::new()
    };
    let part = dir.join(format!("{hash}.part"));
    let mut cmd = input(&src, from, len);
    cmd.args(main_args(info, &vf, &af, loud));
    // New frames run past the last source frame; keep the source length.
    cmd.args(["-t", &proc::ts(len)]);
    cmd.arg(&part).current_dir(dir);
    let result = run(cmd, "bake the enhanced copy");
    let _ = std::fs::remove_file(dir.join(&trf));
    if let Err(e) = result {
        let _ = std::fs::remove_file(&part);
        return Err(e);
    }
    std::fs::rename(&part, &out).with_context(|| format!("cannot write {}", out.display()))?;
    Ok(Baked {
        path: out,
        hash,
        reused: false,
        seconds: t0.elapsed().as_secs_f64(),
    })
}

/// Output arguments of the main pass, up to the output path.
pub fn main_args(info: &MediaInfo, vf: &[String], af: &[String], loud: bool) -> Vec<OsString> {
    let mut a: Vec<String> = Vec::new();
    if info.has_video {
        a.extend(["-map", "0:v:0"].map(String::from));
        if !vf.is_empty() {
            a.extend(["-vf".to_string(), vf.join(",")]);
        }
        a.extend(VIDEO_CODEC.map(String::from));
        let gop = info.fps.max(1.0).round().to_string();
        a.extend(["-g".to_string(), gop]);
    }
    if info.has_audio {
        a.extend(["-map", "0:a:0", "-c:a", "flac"].map(String::from));
        if !af.is_empty() {
            a.extend(["-af".to_string(), af.join(",")]);
        }
        if loud {
            // loudnorm works at 192 kHz; go back to the source rate.
            let rate = if info.sample_rate > 0 {
                info.sample_rate
            } else {
                48000
            };
            a.extend(["-ar".to_string(), rate.to_string()]);
        }
    }
    a.extend(["-f", "matroska"].map(String::from));
    a.into_iter().map(OsString::from).collect()
}

/// `ffmpeg -ss from -t len -i src`, frame exact (input seek + re-encode).
fn input(src: &Path, from: f64, len: f64) -> std::process::Command {
    let mut cmd = proc::ffmpeg();
    cmd.arg("-y");
    if from > 0.0 {
        cmd.args(["-ss", &proc::ts(from)]);
    }
    cmd.args(["-t", &proc::ts(len)]).arg("-i").arg(src);
    cmd
}

/// Runs ffmpeg to the end; the error says what it was doing and why it failed.
fn run(mut cmd: std::process::Command, what: &str) -> Result<()> {
    let out = cmd
        .output()
        .context("cannot start ffmpeg (is it installed?)")?;
    if !out.status.success() {
        let err = String::from_utf8_lossy(&out.stderr);
        bail!("ffmpeg could not {what}: {}", tail(&err, 6));
    }
    Ok(())
}

/// The last `n` lines of ffmpeg's output in their order: the cause first.
fn tail(err: &str, n: usize) -> String {
    let lines: Vec<&str> = err.lines().filter(|l| !l.trim().is_empty()).collect();
    lines[lines.len().saturating_sub(n)..].join(" | ")
}

/// First loudnorm pass over the cleaned audio.
fn measure_loudness(src: &Path, from: f64, len: f64, af: &[String]) -> Result<Option<Measured>> {
    let mut cmd = proc::command(proc::ffmpeg_path());
    cmd.args(["-hide_banner", "-nostdin", "-nostats", "-loglevel", "info"]);
    if from > 0.0 {
        cmd.args(["-ss", &proc::ts(from)]);
    }
    cmd.args(["-t", &proc::ts(len)]).arg("-i").arg(src);
    let mut chain = af.to_vec();
    chain.push("loudnorm=I=-16:TP=-1.5:LRA=11:print_format=json".into());
    cmd.args([
        "-vn",
        "-map",
        "0:a:0",
        "-af",
        &chain.join(","),
        "-f",
        "null",
        "-",
    ]);
    let out = cmd
        .output()
        .context("cannot start ffmpeg (is it installed?)")?;
    let err = String::from_utf8_lossy(&out.stderr);
    if !out.status.success() {
        bail!("ffmpeg could not measure the loudness: {}", tail(&err, 6));
    }
    Ok(parse_loudnorm(&err))
}

/// Filters this ffmpeg build has (`ffmpeg -filters`), read once.
fn filters() -> &'static Vec<String> {
    static F: OnceLock<Vec<String>> = OnceLock::new();
    F.get_or_init(|| match proc::ffmpeg().arg("-filters").output() {
        Ok(out) => filter_names(&String::from_utf8_lossy(&out.stdout)),
        Err(_) => Vec::new(),
    })
}

/// Names in an `ffmpeg -filters` list: rows of flags, name and
/// `inputs->outputs` (3 flag columns before ffmpeg 8, 2 since).
fn filter_names(list: &str) -> Vec<String> {
    list.lines()
        .filter_map(|l| {
            let mut it = l.split_whitespace().skip(1);
            let name = it.next()?;
            it.next()?.contains("->").then(|| name.to_string())
        })
        .collect()
}

pub fn has_filter(name: &str) -> bool {
    filters().iter().any(|f| f == name)
}

/// Fails early, naming what is missing, when this ffmpeg cannot do the steps.
fn check_tools(steps: &BakeSteps, info: &MediaInfo) -> Result<()> {
    let audio = if info.has_audio {
        steps.audio.filters()
    } else {
        Vec::new()
    };
    let mut need: Vec<&str> = audio.iter().filter_map(|f| f.split('=').next()).collect();
    if info.has_audio && steps.loudness.is_some() {
        need.push("loudnorm");
    }
    if info.has_video && steps.has_video() {
        if !encoders().iter().any(|e| e == "libx264") {
            bail!("this ffmpeg has no libx264 encoder; install a full ffmpeg build (ffmpeg.org)");
        }
        need.extend(steps.denoise.filter_name());
        if steps.stabilize && !has_filter("vidstabdetect") {
            need.push("deshake");
        }
        if steps.fps > 0.0 {
            need.extend(["tpad", "minterpolate"]);
        }
    }
    if let Some(missing) = need.iter().find(|f| !has_filter(f)) {
        bail!(
            "this ffmpeg has no {missing} filter; install a full ffmpeg build (ffmpeg.org, \
             or gyan.dev on Windows)"
        );
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn range_and_offset() {
        // 1 s handles, start on a frame, end clamped to the file.
        let (from, to) = range(118.3, 121.3, 734.0, 24.0);
        assert_eq!(
            from,
            2815.0 / 24.0,
            "frame 2815 is the last one before 117.3 s"
        );
        assert!((to - 122.3).abs() < 1e-9);
        assert_eq!(range(0.4, 2.0, 2.5, 30.0), (0.0, 2.5));
        // The new in plus the offset gives the old in back to the last bit.
        for (orig, from) in [(118.3, 2815.0 / 24.0), (1.3, 7.0 / 24.0), (0.1, 0.0)] {
            let local = orig - from;
            assert_eq!(local + exact_offset(orig, local), orig);
        }
    }

    #[test]
    fn errors_keep_the_ffmpeg_order() {
        let err = "banner\nNo such filter: 'x'\n\nError opening filters!\n";
        assert_eq!(tail(err, 2), "No such filter: 'x' | Error opening filters!");
        assert_eq!(tail("one", 6), "one");
    }

    #[test]
    fn reads_old_and_new_filter_lists() {
        let v7 = " T.. = Timeline support\n ... abench    A->A  Benchmark.\n\
                  TSC hqdn3d    V->V  Apply a High Quality 3D Denoiser.\n";
        let v8 = "  .S. = Slice threading\n  | = Source or sink filter\n  ------\n\
                  TS hqdn3d    V->V  Apply a High Quality 3D Denoiser.\n\
                  .. loudnorm  A->A  EBU R128 loudness normalization\n";
        assert_eq!(filter_names(v7), ["abench", "hqdn3d"]);
        assert_eq!(filter_names(v8), ["hqdn3d", "loudnorm"]);
    }

    #[test]
    fn hash_follows_inputs() {
        let dir = tempfile::tempdir().unwrap();
        let src = dir.path().join("a.mp4");
        std::fs::write(&src, b"one").unwrap();
        let s = example();
        let h = hash(&src, 1.0, 4.0, &s);
        assert_eq!(h.len(), 16);
        assert_eq!(h, hash(&src, 1.0, 4.0, &s), "same inputs, same file");
        assert_ne!(h, hash(&src, 1.0, 4.5, &s), "range is part of it");
        let light = BakeSteps {
            denoise: Denoise::Medium,
            ..s.clone()
        };
        assert_ne!(h, hash(&src, 1.0, 4.0, &light), "steps are part of it");
        let noisier = BakeSteps {
            noise: 6.0,
            ..s.clone()
        };
        assert_ne!(h, hash(&src, 1.0, 4.0, &noisier), "so is the noise");
        std::fs::write(&src, b"other content").unwrap();
        assert_ne!(
            h,
            hash(&src, 1.0, 4.0, &s),
            "a changed source is part of it"
        );
    }

    #[test]
    fn reuses_an_existing_bake() {
        let dir = tempfile::tempdir().unwrap();
        let src = dir.path().join("a.mp4");
        std::fs::write(&src, b"x").unwrap();
        let s = example();
        let abs = std::path::absolute(&src).unwrap();
        let out = dir.path().join(format!("{}.mkv", hash(&abs, 0.0, 2.0, &s)));
        std::fs::write(&out, b"baked").unwrap();
        let info = MediaInfo {
            path: src.display().to_string(),
            duration: 2.0,
            has_video: true,
            has_audio: true,
            still: false,
            width: 64,
            height: 36,
            fps: 30.0,
            fps_exact: "30".into(),
            video_codec: None,
            audio_codec: None,
            sample_rate: 48000,
            channels: 2,
            pix_fmt: None,
            bit_rate: 0,
            size_bytes: 1,
        };
        let b = bake(&src, &info, (0.0, 2.0), &s, dir.path()).unwrap();
        assert!(b.reused, "no ffmpeg needed for a cached bake");
        assert_eq!(b.path, out);
    }

    #[test]
    fn new_frames_fill_the_whole_range() {
        // A real bake: stabilise and 60 fps on a tiny generated 24 fps clip.
        let dir = tempfile::tempdir().unwrap();
        let src = dir.path().join("a.mkv");
        let made = proc::ffmpeg()
            .args(["-y", "-f", "lavfi", "-i", "testsrc2=s=96x54:r=24:d=2"])
            .args(["-c:v", "libx264", "-preset", "ultrafast"])
            .arg(&src)
            .output()
            .is_ok_and(|o| o.status.success());
        if !made || !has_filter("minterpolate") || !has_filter("vidstabdetect") {
            eprintln!("skipped: needs ffmpeg with libx264, minterpolate and vidstab");
            return;
        }
        let info = crate::probe::probe(&src).unwrap();
        let steps = BakeSteps {
            stabilize: true,
            fps: 60.0,
            ..Default::default()
        };
        let from = 13.0 / 24.0;
        let b = bake(&src, &info, (from, from + 1.0), &steps, dir.path()).unwrap();
        let out = proc::ffprobe()
            .args(["-count_frames", "-select_streams", "v:0"])
            .args(["-show_entries", "stream=r_frame_rate,nb_read_frames"])
            .args(["-of", "csv=p=0"])
            .arg(&b.path)
            .output()
            .unwrap();
        let got = String::from_utf8_lossy(&out.stdout);
        assert_eq!(got.trim(), "60/1,60", "1 s at 60 fps, up to the last frame");
    }
}
