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

/// 6 s of a quiet 220 Hz tone and noise with a loud burst every half
/// second, written as WAV: mastering has to turn it up and limit the bursts.
fn write_mix(path: &Path) {
    let rate = 48_000;
    let mut seed: u32 = 7;
    let mut noise = move || {
        seed = seed.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
        (seed >> 8) as f32 / (1u32 << 23) as f32 - 1.0
    };
    let samples: Vec<f32> = (0..rate * 6)
        .flat_map(|i| {
            let t = i as f32 / rate as f32;
            let burst = if i % (rate / 2) < 240 { 0.6 } else { 0.0 };
            let tone = 0.05 * (std::f32::consts::TAU * 220.0 * t).sin();
            let (l, r) = (noise(), noise());
            [tone + 0.02 * l + burst * l, tone + 0.02 * r + burst * r]
        })
        .collect();
    sfx::write_wav(path, &samples, rate as u32).unwrap();
}

fn mix_project(dir: &Path) -> fw_core::Project {
    write_mix(&dir.join("mix.wav"));
    let mut p = fw_core::Project::default();
    let mut c = fw_core::Clip::media("mix.wav", 0.0, 6.0);
    c.id = "c1".into();
    // Animated volume: its steps depend on the block layout.
    c.volume = fw_core::Anim::Keys(vec![
        fw_core::Key {
            t: 0.0,
            v: 1.0,
            ease: fw_core::Ease::Linear,
        },
        fw_core::Key {
            t: 3.0,
            v: 0.4,
            ease: fw_core::Ease::Linear,
        },
    ]);
    p.tracks[1].clips.push(c);
    p
}

/// Integrated loudness and true peak as ffmpeg's EBU R128 meter reads them.
fn ffmpeg_ebur128(file: &Path) -> Option<(f64, f64)> {
    let out = Command::new(proc::ffmpeg_path())
        .args(["-hide_banner", "-nostats", "-i"])
        .arg(file)
        .args(["-filter_complex", "ebur128=peak=true", "-f", "null", "-"])
        .output()
        .ok()?;
    let text = String::from_utf8_lossy(&out.stderr);
    let summary = &text[text.rfind("Summary:")?..];
    let value = |key: &str| -> Option<f64> {
        let rest = &summary[summary.find(key)? + key.len()..];
        rest.split_whitespace().next()?.parse().ok()
    };
    Some((value("I:")?, value("Peak:")?))
}

#[test]
fn mix_without_loudness_target_is_unchanged() {
    if !have_ffmpeg() {
        return;
    }
    let dir = tempfile::tempdir().unwrap();
    let p = mix_project(dir.path());
    assert_eq!(p.settings.loudness, None);
    let mut streamed = Vec::new();
    let report = Mixer::new(&p, dir.path())
        .unwrap()
        .stream(&|| false, &mut |b| {
            streamed.extend_from_slice(b);
            Ok(())
        })
        .unwrap();
    assert!(report.is_none());
    // What exports sent to the encoder before loudness mastering existed.
    let mut m = Mixer::new(&p, dir.path()).unwrap();
    let total = 2 * (m.duration * 48_000.0).round() as usize;
    let (mut rendered, mut block) = (Vec::new(), vec![0f32; 2 * 4800]);
    while rendered.len() < total {
        let n = (total - rendered.len()).min(block.len());
        m.render(&mut block[..n]).unwrap();
        rendered.extend_from_slice(&block[..n]);
    }
    assert_eq!(streamed.len(), rendered.len());
    let bits = |v: &[f32]| v.iter().map(|s| s.to_bits()).collect::<Vec<_>>();
    assert!(bits(&streamed) == bits(&rendered), "samples differ");
}

#[test]
fn mixdown_masters_to_the_loudness_target() {
    if !have_ffmpeg() {
        return;
    }
    let dir = tempfile::tempdir().unwrap();
    let mut p = mix_project(dir.path());
    p.settings.loudness = Some(-14.0);
    let m4a = dir.path().join("mastered.m4a");
    let mixdown = Mixer::new(&p, dir.path())
        .unwrap()
        .mixdown(&m4a, &|| false)
        .unwrap()
        .unwrap();
    let r = mixdown.master.expect("a mastering report");
    let (before, after) = (r.input.lufs.unwrap(), r.output.lufs.unwrap());
    assert!(before < -20.0, "the test mix should start quiet: {before}");
    assert!((after + 14.0).abs() < 0.5, "{r:?}");
    assert!(r.output.true_peak.unwrap() <= -1.45, "{r:?}");
    // The encoded file, by our meter and by ffmpeg's: the encoder's own
    // overshoot is taken off by a second encode with a lower limiter.
    let file = r.encoded.expect("the encoded file is measured");
    assert_eq!(r.true_peak_limit, -1.5);
    assert!((file.lufs.unwrap() + 14.0).abs() < 0.5, "{r:?}");
    assert!(file.true_peak.unwrap() <= -1.3, "{r:?}");
    let (i, peak) = ffmpeg_ebur128(&m4a).expect("ffmpeg ebur128 summary");
    eprintln!(
        "mastered: mix {after:.2} LUFS {:.2} dBTP, file {:.2} LUFS {:.2} dBTP, ffmpeg {i} LUFS {peak} dBTP",
        r.output.true_peak.unwrap(),
        file.lufs.unwrap(),
        file.true_peak.unwrap()
    );
    assert!((i + 14.0).abs() < 0.5, "ffmpeg reads {i} LUFS");
    assert!((i - file.lufs.unwrap()).abs() < 0.3, "meters disagree");
    assert!(peak <= -1.2, "ffmpeg true peak {peak}");
}
