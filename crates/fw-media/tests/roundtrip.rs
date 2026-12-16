//! Needs ffmpeg on PATH; skips itself when it is missing.

use std::path::Path;
use std::process::Command;

use fw_media::*;

fn have_ffmpeg() -> bool {
    Command::new(proc::ffmpeg_path())
        .arg("-version")
        .output()
        .is_ok_and(|o| o.status.success())
}

fn make_clip(out: &Path) {
    let ok = proc::ffmpeg()
        .args([
            "-y",
            "-f",
            "lavfi",
            "-i",
            "testsrc2=s=320x240:r=25:d=2",
            "-f",
            "lavfi",
            "-i",
            "sine=f=440:d=2",
        ])
        .args([
            "-c:v",
            "libx264",
            "-g",
            "10",
            "-pix_fmt",
            "yuv420p",
            "-c:a",
            "aac",
            "-shortest",
        ])
        .arg(out)
        .status()
        .unwrap()
        .success();
    assert!(ok);
}

#[test]
fn probe_decode_encode() {
    if !have_ffmpeg() {
        eprintln!("skipped: no ffmpeg");
        return;
    }
    let dir = tempfile::tempdir().unwrap();
    let src = dir.path().join("in.mp4");
    make_clip(&src);

    let info = probe(&src).unwrap();
    assert_eq!((info.width, info.height), (320, 240));
    assert!((info.fps - 25.0).abs() < 0.01);
    assert!(info.has_audio && (info.duration - 2.0).abs() < 0.1);

    let mut r = VideoReader::new(&src, 160, 120, info.fps, info.duration);
    let mut prev = Vec::new();
    for k in 0..10 {
        let f = r.frame_at(k as f64 * 0.04).unwrap();
        assert_eq!(f.data.len(), frame_len(160, 120, PixelFormat::I420));
        assert!((f.t - k as f64 * 0.04).abs() < 1e-6, "frame {k} at {}", f.t);
        assert_ne!(f.data, prev, "frame {k} repeated");
        prev = f.data.clone();
    }
    assert_eq!(r.seeks, 1, "sequential reads must not seek");
    let back = r.frame_at(1.2).unwrap().t;
    assert!((back - 1.2).abs() < 1e-6);
    let held = r.frame_at(5.0).unwrap().t;
    assert!(held < 2.0 && held > 1.9, "hold last frame, got {held}");

    let out = dir.path().join("out.mp4");
    let opts = EncodeOptions {
        hardware: false,
        ..Default::default()
    };
    let mut enc = Encoder::spawn(&out, 160, 120, 25.0, &opts).unwrap();
    let mut r = VideoReader::new(&src, 160, 120, info.fps, info.duration);
    for k in 0..25 {
        let data = r.frame_at(k as f64 / 25.0).unwrap().data.clone();
        enc.write_frame(&data).unwrap();
    }
    enc.finish().unwrap();
    let o = probe(&out).unwrap();
    assert_eq!((o.width, o.height), (160, 120));
    assert!((o.duration - 1.0).abs() < 0.1);

    let mono = decode_mono(&src, 8000, 0.0, Some(1.0)).unwrap();
    assert!((mono.len() as i64 - 8000).abs() < 100);
    assert!(mono.iter().fold(0f32, |m, s| m.max(s.abs())) > 0.1);
}

#[test]
fn mixer_fades_and_speed() {
    if !have_ffmpeg() {
        return;
    }
    let dir = tempfile::tempdir().unwrap();
    let src = dir.path().join("in.mp4");
    make_clip(&src);
    let mut p = fw_core::Project::default();
    let mut c = fw_core::Clip::media("in.mp4", 0.0, 1.0);
    c.id = "c1".into();
    c.fade_in = 0.5;
    c.speed = fw_core::Anim::Const(2.0);
    p.tracks[1].clips.push(c);
    let mut m = Mixer::new(&p, dir.path()).unwrap();
    let mut buf = vec![0f32; 2 * 48000];
    m.render(&mut buf).unwrap();
    let peak = |a: &[f32]| a.iter().fold(0f32, |m, s| m.max(s.abs()));
    assert!(peak(&buf[..200]) < 0.01, "fade starts silent");
    assert!(
        peak(&buf[2 * 30000..2 * 40000]) > 0.08,
        "audible after fade"
    );
    let m4a = dir.path().join("a.m4a");
    let out = Mixer::new(&p, dir.path())
        .unwrap()
        .mixdown(&m4a, &|| false)
        .unwrap();
    assert!(out.is_some() && probe(&m4a).unwrap().has_audio);
}
