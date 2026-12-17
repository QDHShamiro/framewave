//! `enhance` through the real binary: plans, effects, undo and `--off`
//! without ffmpeg, then one real bake on a tiny generated clip.

use std::path::Path;
use std::process::Command;

use serde_json::{Value, json};

fn fw(dir: &Path, args: &[&str]) -> (bool, String) {
    let out = Command::new(env!("CARGO_BIN_EXE_framewave"))
        .args(args)
        .current_dir(dir)
        .output()
        .unwrap();
    let text =
        String::from_utf8_lossy(&out.stdout).to_string() + &String::from_utf8_lossy(&out.stderr);
    (out.status.success(), text)
}

fn json(dir: &Path, args: &[&str]) -> Value {
    let (good, text) = fw(dir, args);
    assert!(good, "framewave {} failed:\n{text}", args.join(" "));
    serde_json::from_str(&text)
        .unwrap_or_else(|e| panic!("framewave {}: not JSON ({e}):\n{text}", args.join(" ")))
}

fn clip(dir: &Path) -> Value {
    let p: Value =
        serde_json::from_str(&std::fs::read_to_string(dir.join("p.fw.json")).unwrap()).unwrap();
    p["tracks"][0]["clips"][0].clone()
}

fn steps(r: &Value) -> Vec<&str> {
    r["enhanced"][0]["plan"]
        .as_array()
        .unwrap()
        .iter()
        .filter_map(|s| s["step"].as_str())
        .collect()
}

#[test]
fn manual_steps_undo_and_off_without_ffmpeg() {
    let tmp = tempfile::tempdir().unwrap();
    let dir = tmp.path();
    let project = json!({
        "settings": {"width": 640, "height": 360, "fps": 30},
        "tracks": [{"id": "v1", "kind": "video", "clips": [{
            "id": "c1", "start": 0, "duration": 2, "src": "clip.mp4", "in": 0.5,
            "effects": [{"plugin": "grade", "params": {"saturation": 1.2}}]
        }]}]
    });
    std::fs::write(dir.join("p.fw.json"), project.to_string()).unwrap();
    // One edit first, so the file is in the form the tool writes.
    let name = r#"[{"op":"set","clip":"c1","path":"name","value":"shot"}]"#;
    json(dir, &["apply", "p.fw.json", name]);
    let original = clip(dir);
    let args = [
        "enhance",
        "p.fw.json",
        "--clip",
        "c1",
        "--sharpen",
        "0.4",
        "--deband",
        "--color",
        "off",
    ];

    let dry = json(dir, &[&args[..], &["--dry-run"][..]].concat());
    assert_eq!(dry["dry_run"], true);
    assert_eq!(steps(&dry), ["sharpen", "deband"], "{dry}");
    assert_eq!(clip(dir), original, "--dry-run changes nothing");

    let r = json(dir, &args);
    assert_eq!(r["ok"], true, "{r}");
    let c = clip(dir);
    let fx: Vec<&str> = c["effects"]
        .as_array()
        .unwrap()
        .iter()
        .map(|e| e["plugin"].as_str().unwrap())
        .collect();
    assert_eq!(fx, ["deband", "sharpen", "grade"], "{c}");
    assert_eq!(c["effects"][1]["params"]["amount"], 0.4);
    assert_eq!(c["src"], "clip.mp4", "no bake for GPU steps");
    assert_eq!(c["enhance"]["source"], "clip.mp4");
    assert_eq!(c["enhance"]["settings"]["sharpen"], 0.4);

    // A later run changes one step and keeps the others.
    let r = json(dir, &["enhance", "p.fw.json", "--sharpen", "0"]);
    assert_eq!(steps(&r), ["deband"], "{r}");
    assert_eq!(clip(dir)["effects"].as_array().unwrap().len(), 2);

    // One undo step per call; --off restores the clip exactly.
    json(dir, &["undo", "p.fw.json"]);
    assert_eq!(clip(dir)["effects"].as_array().unwrap().len(), 3);
    let r = json(dir, &["enhance", "p.fw.json", "--off"]);
    assert_eq!(r["enhanced"][0]["restored"], true, "{r}");
    assert_eq!(clip(dir), original);

    let (good, err) = fw(dir, &["enhance", "p.fw.json", "--off", "--deband"]);
    assert!(!good && err.contains("--off"), "{err}");
    let (good, err) = fw(dir, &["enhance", "p.fw.json", "--denoise", "max"]);
    assert!(!good && err.contains("light, medium or strong"), "{err}");
    let (good, err) = fw(dir, &["enhance", "p.fw.json", "--clip", "nope"]);
    assert!(!good && err.contains("nope"), "{err}");
}

fn ffmpeg(dir: &Path, args: &[&str]) -> bool {
    Command::new("ffmpeg")
        .args(["-hide_banner", "-loglevel", "error", "-y"])
        .args(args)
        .current_dir(dir)
        .status()
        .is_ok_and(|s| s.success())
}

#[test]
fn bakes_reuses_and_restores() {
    let tmp = tempfile::tempdir().unwrap();
    let dir = tmp.path();
    let made = ffmpeg(
        dir,
        &[
            "-f",
            "lavfi",
            "-i",
            "testsrc2=s=320x180:r=30:d=5,noise=alls=12:allf=t",
            "-f",
            "lavfi",
            "-i",
            "sine=f=440:d=5",
            "-c:v",
            "libx264",
            "-preset",
            "ultrafast",
            "-pix_fmt",
            "yuv420p",
            "-c:a",
            "aac",
            "-shortest",
            "clip.mp4",
        ],
    );
    if !made {
        eprintln!("skipped: no ffmpeg with libx264");
        return;
    }
    json(dir, &["new", "p.fw.json", "--media", "clip.mp4"]);
    json(
        dir,
        &[
            "apply",
            "p.fw.json",
            r#"[{"op":"set","clip":"c1","path":"in","value":2},
                {"op":"set","clip":"c1","path":"duration","value":1}]"#,
        ],
    );
    let original = clip(dir);

    let r = json(dir, &["enhance", "p.fw.json", "--denoise", "light"]);
    let applied = &r["enhanced"][0]["applied"];
    assert_eq!(applied["reused"], false, "{r}");
    let c = clip(dir);
    let src = c["src"].as_str().unwrap();
    assert!(
        src.starts_with(".framewave/enhanced/") && src.ends_with(".mkv"),
        "{c}"
    );
    assert!(dir.join(src).is_file());
    // Used 2..3 s plus 1 s handles: the copy starts at 1 s.
    assert!((c["in"].as_f64().unwrap() - 1.0).abs() < 0.05, "{c}");
    assert_eq!(c["enhance"]["source"], "clip.mp4");
    let e = &c["enhance"];
    let local = c["in"].as_f64().unwrap() + e["offset"].as_f64().unwrap();
    assert_eq!(local, 2.0, "in + offset is the original in point exactly");
    assert!((e["length"].as_f64().unwrap() - 3.0).abs() < 0.05, "{e}");
    let v = json(dir, &["validate", "p.fw.json"]);
    assert!(!v.to_string().contains("enhanced copy"), "{v}");

    let r = json(dir, &["enhance", "p.fw.json", "--denoise", "light"]);
    assert_eq!(r["enhanced"][0]["applied"]["reused"], true, "{r}");

    json(dir, &["enhance", "p.fw.json", "--off"]);
    assert_eq!(clip(dir), original, "--off restores media and in point");
}

#[test]
fn denoise_strength_follows_the_noise() {
    // Sigma 8 noise at 800 px reads about 2 at the 640 px analysis size;
    // the old fixed strength left 87 % of it. Grey, so no colour clips.
    let tmp = tempfile::tempdir().unwrap();
    let dir = tmp.path();
    let noisy = "testsrc2=s=800x450:r=24:d=1,hue=s=0,format=yuv420p,noise=c0s=16:c0f=t";
    let made = ffmpeg(
        dir,
        &[
            "-f",
            "lavfi",
            "-i",
            noisy,
            "-c:v",
            "libx264",
            "-preset",
            "ultrafast",
            "-crf",
            "12",
            "-pix_fmt",
            "yuv420p",
            "clip.mp4",
        ],
    );
    if !made {
        eprintln!("skipped: no ffmpeg with libx264");
        return;
    }
    json(dir, &["new", "p.fw.json", "--media", "clip.mp4"]);
    let plain = json(
        dir,
        &["enhance", "p.fw.json", "--dry-run", "--color", "auto"],
    );
    let full = &plain["enhanced"][0]["analysis"]["noise_full"];
    assert!(
        full.is_null(),
        "full-size noise only for a denoise: {plain}"
    );
    let r = json(dir, &["enhance", "p.fw.json", "--denoise", "medium"]);
    let before = r["enhanced"][0]["analysis"]["noise_full"].as_f64().unwrap();
    assert!(before > 6.0, "{r}");
    let baked = clip(dir)["src"].as_str().unwrap().to_string();
    json(dir, &["new", "q.fw.json", "--media", &baked]);
    let q = json(
        dir,
        &["enhance", "q.fw.json", "--dry-run", "--denoise", "light"],
    );
    let after = q["enhanced"][0]["analysis"]["noise_full"].as_f64().unwrap();
    assert!(after < 0.6 * before, "noise {before} -> {after}");
}
