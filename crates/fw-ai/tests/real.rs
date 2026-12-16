//! End-to-end checks on real files made by ffmpeg (skipped without ffmpeg).

use std::process::Command;

use fw_ai::{reframe, silence};
use fw_core::{Anim, Clip, Editor, Op, Project};
use fw_media::proc;

fn have_ffmpeg() -> bool {
    Command::new(proc::ffmpeg_path())
        .arg("-version")
        .output()
        .is_ok_and(|o| o.status.success())
}

#[test]
fn reframe_follows_subject_and_silence_is_found() {
    if !have_ffmpeg() {
        eprintln!("skipped: no ffmpeg");
        return;
    }
    let dir = tempfile::tempdir().unwrap();
    let src = dir.path().join("talk.mp4");
    // A moving textured box on the left third; tone, 1 s pause, tone.
    let ok = proc::ffmpeg()
        .args([
            "-y",
            "-f",
            "lavfi",
            "-i",
            "color=c=black:s=640x360:r=25:d=3",
        ])
        .args(["-f", "lavfi", "-i", "testsrc2=s=120x120:r=25:d=3"])
        .args([
            "-f",
            "lavfi",
            "-i",
            "aevalsrc='if(between(t,1,2),0,0.4*sin(2*PI*300*t))':s=16000:d=3",
        ])
        .args([
            "-filter_complex",
            "[0][1]overlay=x='60+10*sin(t*3)':y=120[v]",
            "-map",
            "[v]",
            "-map",
            "2:a",
        ])
        .args([
            "-c:v",
            "libx264",
            "-pix_fmt",
            "yuv420p",
            "-c:a",
            "aac",
            "-shortest",
        ])
        .arg(&src)
        .status()
        .unwrap()
        .success();
    assert!(ok);

    let mut p = Project::with_size(1920, 1080, 25.0);
    let mut ed = Editor::new(p.clone());
    ed.edit(&[Op::AddClip {
        track: "v1".into(),
        clip: Clip::media("talk.mp4", 0.0, 3.0),
    }])
    .unwrap();
    p = ed.into_project();

    let audio = fw_ai::timeline_audio(&p, dir.path(), 16_000).unwrap();
    let r = silence::detect(&audio, 16_000, &Default::default());
    assert_eq!(r.ranges.len(), 1, "{r:?}");
    assert!(
        (r.ranges[0].0 - 1.12).abs() < 0.08 && (r.ranges[0].1 - 1.88).abs() < 0.08,
        "{r:?}"
    );

    let ops = reframe::reframe(&p, dir.path(), &Default::default()).unwrap();
    let mut ed = Editor::new(p);
    ed.edit(&ops).unwrap();
    let p = ed.project();
    assert_eq!((p.settings.width, p.settings.height), (1080, 1920));
    let c = &p.tracks[0].clips[0];
    // Box centre is at x≈120 of 640 (0.19); a centred crop would miss it.
    // The pan must move the picture right, close to the left edge limit.
    let x = match &c.transform.x {
        Anim::Const(v) => *v,
        Anim::Keys(k) => k[0].v,
    };
    assert!(x > 700.0, "x = {x}");
}
