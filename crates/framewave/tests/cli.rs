//! Runs the real `framewave` binary on media made by ffmpeg, the way a
//! person or an AI agent would. Skips itself without ffmpeg; the picture
//! steps skip without a GPU.

use std::path::Path;
use std::process::Command;

use serde_json::Value;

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

fn ok(dir: &Path, args: &[&str]) -> String {
    let (good, text) = fw(dir, args);
    assert!(good, "framewave {} failed:\n{text}", args.join(" "));
    text
}

fn json(dir: &Path, args: &[&str]) -> Value {
    let text = ok(dir, args);
    serde_json::from_str(&text)
        .unwrap_or_else(|e| panic!("framewave {}: not JSON ({e}):\n{text}", args.join(" ")))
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
fn edit_undo_and_render_through_the_cli() {
    let tmp = tempfile::tempdir().unwrap();
    let dir = tmp.path();
    // 4 s of picture with a tone that pauses from 1.5 to 2.5 s.
    if !ffmpeg(
        dir,
        &[
            "-f",
            "lavfi",
            "-i",
            "testsrc2=s=640x360:r=30:d=4",
            "-f",
            "lavfi",
            "-i",
            "sine=f=440:d=4,volume='if(between(t,1.5,2.5),0,1)':eval=frame",
            "-c:v",
            "libx264",
            "-preset",
            "ultrafast",
            "-pix_fmt",
            "yuv420p",
            "-c:a",
            "aac",
            "-shortest",
            "talk.mp4",
        ],
    ) {
        eprintln!("skipped: no ffmpeg");
        return;
    }

    let r = json(dir, &["new", "p.fw.json", "--media", "talk.mp4"]);
    assert_eq!(r["ok"], true);
    let info = json(dir, &["info", "p.fw.json", "--json"]);
    assert_eq!(info["settings"]["width"], 640);
    assert!(
        (info["duration"].as_f64().unwrap() - 4.0).abs() < 0.1,
        "{info}"
    );

    // Edits a person would make, then a bad one that must fail cleanly.
    json(
        dir,
        &[
            "text",
            "p.fw.json",
            "Hello",
            "--at",
            "0.5",
            "--duration",
            "2",
        ],
    );
    json(dir, &["split", "p.fw.json", "c1", "--at", "3"]);
    let (good, err) = fw(dir, &["split", "p.fw.json", "nope", "--at", "1"]);
    assert!(!good && err.contains("nope"), "{err}");

    // Undo takes back the split, redo puts it back.
    let clips = |d: &Path| {
        json(d, &["info", "p.fw.json", "--json"])["tracks"]
            .as_array()
            .unwrap()
            .iter()
            .map(|t| t["clips"].as_array().unwrap().len())
            .sum::<usize>()
    };
    let after_split = clips(dir);
    ok(dir, &["undo", "p.fw.json"]);
    assert_eq!(clips(dir), after_split - 1);
    ok(dir, &["redo", "p.fw.json"]);
    assert_eq!(clips(dir), after_split);

    // The pause is found and cut; the timeline gets shorter.
    let s = json(dir, &["silence", "p.fw.json"]);
    let d = s["duration"].as_f64().unwrap();
    assert!((2.9..3.5).contains(&d), "{s}");

    // Ops as JSON, like an agent sends them.
    json(
        dir,
        &[
            "apply",
            "p.fw.json",
            r#"[{"op":"set","clip":"c1","path":"volume","value":0.5}]"#,
        ],
    );
    json(dir, &["validate", "p.fw.json"]);

    let doctor = json(dir, &["doctor"]);
    if doctor["gpu"].is_null() {
        eprintln!("skipped picture steps: no GPU");
        return;
    }
    let f = json(dir, &["frame", "p.fw.json", "--at", "1", "-o", "f.png"]);
    assert_eq!(f["width"], 640);
    assert!(dir.join("f.png").metadata().unwrap().len() > 1000);
    let r = json(
        dir,
        &["render", "p.fw.json", "-o", "out.mp4", "--scale", "0.5"],
    );
    assert_eq!(r["width"], 320);
    let probe = json(dir, &["probe", "out.mp4"]);
    let len = probe["duration"].as_f64().unwrap();
    assert!((len - d).abs() < 0.15, "rendered {len}s, timeline {d}s");
}

#[test]
fn text_fill_shadow_glow_and_motion_through_the_cli() {
    let tmp = tempfile::tempdir().unwrap();
    let dir = tmp.path();
    json(
        dir,
        &["new", "p.fw.json", "--width", "640", "--height", "360"],
    );
    // A bare --shadow is the default shadow, even with a flag after it.
    let neon = [
        "text",
        "p.fw.json",
        "Neon",
        "--fill",
        "linear(#ff0000,#0000ff,90)",
        "--shadow",
        "--glow",
        "#00ffff,30,2",
        "--motion",
        "blur-in",
    ];
    json(dir, &neon);
    let drop = ["--at", "3", "--shadow", "#ff0000,4", "--motion", "bounce"];
    json(dir, &[&["text", "p.fw.json", "Drop"][..], &drop].concat());
    let info = json(dir, &["info", "p.fw.json", "--json"]);
    let texts: Vec<&Value> = info["tracks"]
        .as_array()
        .unwrap()
        .iter()
        .flat_map(|t| t["clips"].as_array().unwrap())
        .map(|c| &c["text"])
        .collect();
    let (neon, drop) = (texts[0], texts[1]);
    assert_eq!(neon["fill"], "linear(#ff0000,#0000ff,90)");
    let shadow = serde_json::json!({"color": "#000000b3", "x": 0.0, "y": 6.0, "blur": 12.0});
    assert_eq!(neon["shadow"], shadow);
    let glow = serde_json::json!({"color": "#00ffff", "radius": 30.0, "strength": 2.0});
    assert_eq!(neon["glow"], glow);
    assert_eq!(neon["anim"]["style"], "blur_in");
    assert_eq!(
        (
            drop["shadow"]["color"].as_str(),
            drop["shadow"]["x"].as_f64()
        ),
        (Some("#ff0000"), Some(4.0))
    );
    assert_eq!(drop["anim"]["style"], "bounce");

    // Bad values fail, naming the value and the forms that work.
    for (flag, value, hint) in [
        ("--fill", "linear(red,blue)", "radial(#a,#b)"),
        ("--shadow", "#000,0,6,999", "COLOR,X,Y,BLUR"),
        ("--glow", "teal", "COLOR,RADIUS,STRENGTH"),
        ("--motion", "spin", "blur_in, reveal, wave, glitch, bounce"),
    ] {
        let (good, err) = fw(dir, &["text", "p.fw.json", "x", flag, value]);
        assert!(
            !good && err.contains(value) && err.contains(hint),
            "{flag} {value}: {err}"
        );
    }
}
