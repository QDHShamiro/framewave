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

/// Runs one command line whose arguments hold no spaces.
fn line(dir: &Path, words: &str) -> Value {
    json(dir, &words.split(' ').collect::<Vec<_>>())
}

#[test]
fn shapes_through_the_cli() {
    let tmp = tempfile::tempdir().unwrap();
    let dir = tmp.path();
    line(dir, "new s.fw.json --width 640 --height 360");
    let star = line(
        dir,
        "shape s.fw.json star --w 200 --fill none --stroke #ffcc00 --stroke-width 10 \
         --radius 6 --draw 1 --x -120 --name badge",
    );
    assert_eq!(star["ok"], true, "{star}");
    line(
        dir,
        "shape s.fw.json pie --w 160 --fill linear(#ff0000,#0000ff,90) --stroke #ffffff \
         --dash 12,8 --draw 2 --x 160",
    );
    line(dir, "keyframe s.fw.json c1 shape.trim_offset --t 2 --v 0.5");
    line(dir, "set s.fw.json c2 shape.width 200");
    line(dir, "move s.fw.json c2 --to 0.5");
    // The CLI parses `nan`; it must be refused, not saved as null.
    let (good, text) = fw(dir, &["shape", "s.fw.json", "rect", "--x", "nan"]);
    assert!(
        !good && text.contains("--x must be a finite number"),
        "{text}"
    );

    // The look survives the edits; keys are clip-local, so they move along.
    let info = line(dir, "info s.fw.json --json");
    assert_eq!(info["issues"], serde_json::json!([]), "{info}");
    let pie = info["tracks"]
        .as_array()
        .unwrap()
        .iter()
        .flat_map(|t| t["clips"].as_array().unwrap())
        .find(|c| c["id"] == "c2")
        .unwrap();
    assert_eq!(pie["start"], 0.5);
    assert_eq!(pie["shape"]["kind"], "pie");
    assert_eq!(pie["shape"]["width"], 200.0);
    assert_eq!(pie["shape"]["dash"], serde_json::json!([12.0, 8.0]));
    assert_eq!(pie["shape"]["trim_end"][1]["t"], 2.0);

    let (good, text) = fw(dir, &["shape", "s.fw.json", "blob"]);
    assert!(!good && text.contains("use rect, ellipse"), "{text}");
    let bad_key = "keyframe s.fw.json c1 shape.points --t 0 --v 6";
    let (good, text) = fw(dir, &bad_key.split(' ').collect::<Vec<_>>());
    assert!(!good && text.contains("shape.trim_end"), "{text}");

    if line(dir, "doctor")["gpu"].is_null() {
        eprintln!("skipped picture steps: no GPU");
        return;
    }
    let f = line(dir, "frame s.fw.json --at 1.5 -o s.png");
    assert_eq!(f["warnings"], serde_json::json!([]), "{f}");
    // The star outline round 200,180 is fully drawn by now. The pie round
    // 480,180 is half drawn: only its right half shows, with the middle of
    // its red-to-blue fill.
    expect_rgb(
        &dir.join("s.png"),
        &[
            (213, 112, [255, 204, 0]),
            (200, 180, [0, 0, 0]),
            (530, 180, [128, 0, 128]),
            (430, 180, [0, 0, 0]),
        ],
    );
}

/// Checks pixels `(x, y, rgb)` of a PNG from the `frame` command.
fn expect_rgb(png_file: &Path, spots: &[(u32, u32, [u8; 3])]) {
    let file = std::io::BufReader::new(std::fs::File::open(png_file).unwrap());
    let mut reader = png::Decoder::new(file).read_info().unwrap();
    let mut rgba = vec![0; reader.output_buffer_size().unwrap()];
    let info = reader.next_frame(&mut rgba).unwrap();
    assert_eq!(info.color_type, png::ColorType::Rgba);
    for &(x, y, want) in spots {
        let i = ((y * info.width + x) * 4) as usize;
        let got = &rgba[i..i + 3];
        let near = got.iter().zip(want).all(|(g, v)| g.abs_diff(v) <= 8);
        assert!(near, "pixel ({x},{y}) is {got:?}, expected {want:?}");
    }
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
