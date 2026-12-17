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

/// Empty 1280x720 project at `fps`.
fn canvas(dir: &Path, fps: &str) {
    json(
        dir,
        &[
            "new",
            "p.fw.json",
            "--width",
            "1280",
            "--height",
            "720",
            "--fps",
            fps,
        ],
    );
}

fn info(dir: &Path) -> Value {
    json(dir, &["info", "p.fw.json", "--json"])
}

/// Track and clip of clip `id`.
fn find_clip(info: &Value, id: &Value) -> (Value, Value) {
    for t in info["tracks"].as_array().unwrap() {
        for c in t["clips"].as_array().unwrap() {
            if c["id"] == *id {
                return (t.clone(), c.clone());
            }
        }
    }
    panic!("no clip {id} in {info}");
}

#[test]
fn sticker_pops_in_on_its_own_track_and_reuses_its_file() {
    let tmp = tempfile::tempdir().unwrap();
    let dir = tmp.path();
    canvas(dir, "30");
    let pink = ["--color", "#ff3366"];
    let r = json(
        dir,
        &[&["sticker", "p.fw.json", "heart", "--at", "1"][..], &pink].concat(),
    );
    assert!(r.get("issues").is_none(), "{r}");
    let s = &r["stickers"][0];
    assert_eq!(
        (s["kind"].as_str(), s["start"].as_f64(), s["end"].as_f64()),
        (Some("icon"), Some(1.0), Some(2.5)),
        "{r}"
    );
    let file = s["file"].as_str().unwrap();
    assert!(
        file.starts_with("stickers/heart-") && file.ends_with(".svg"),
        "{r}"
    );
    let svg = std::fs::read_to_string(dir.join(file)).unwrap();
    assert!(
        svg.contains("#ff3366") && !svg.contains("currentColor"),
        "{svg}"
    );

    let all = info(dir);
    let (track, clip) = find_clip(&all, &s["clip"]);
    assert_eq!(track["name"], "Stickers");
    let top = all["tracks"].as_array().unwrap().last().unwrap();
    assert_eq!(top["id"], track["id"], "a new track goes on top");
    assert_eq!(clip["src"], file);
    // 0.15 of the 720 px side, from nothing up to 108 % and back.
    let scale = clip["transform"]["scale"].as_array().unwrap();
    let values: Vec<f64> = scale.iter().map(|k| k["v"].as_f64().unwrap()).collect();
    assert_eq!(values, [0.0, 0.15 * 1.08, 0.15], "{clip}");
    assert_eq!(clip["transform"]["opacity"][0]["v"], 0.0);

    // The same sticker later reuses file and track; at the same time it
    // goes on a second track, so clips never overlap.
    let later = json(
        dir,
        &[&["sticker", "p.fw.json", "heart", "--at", "3"][..], &pink].concat(),
    );
    assert_eq!(later["stickers"][0]["file"], file);
    assert_eq!(later["stickers"][0]["track"], track["id"]);
    let white = json(dir, &["sticker", "p.fw.json", "heart", "--at", "1.5"]);
    assert_ne!(white["stickers"][0]["file"], file, "white is another file");
    let (lane, _) = find_clip(&info(dir), &white["stickers"][0]["clip"]);
    assert_eq!(lane["name"], "Stickers 2");
    assert!(white.get("issues").is_none(), "{white}");

    // One undo takes back the whole call, its track too.
    ok(dir, &["undo", "p.fw.json"]);
    let tracks = info(dir)["tracks"].clone();
    assert!(
        tracks
            .as_array()
            .unwrap()
            .iter()
            .all(|t| t["name"] != "Stickers 2")
    );
}

#[test]
fn sticker_rows_start_on_frames_one_after_another() {
    let tmp = tempfile::tempdir().unwrap();
    let dir = tmp.path();
    canvas(dir, "29.97");
    let r = json(
        dir,
        &[
            "sticker",
            "p.fw.json",
            "heart, 🔥 ,star",
            "--at",
            "2",
            "--size",
            "0.2",
            "--pop",
            "loud",
            "--exit",
            "shrink",
        ],
    );
    assert!(r.get("issues").is_none(), "{r}");
    let row = r["stickers"].as_array().unwrap();
    let names: Vec<&str> = row.iter().map(|s| s["name"].as_str().unwrap()).collect();
    assert_eq!(names, ["heart", "fire", "star"]);
    assert_eq!(
        (row[1]["kind"].as_str(), row[1]["emoji"].as_str()),
        (Some("emoji"), Some("🔥"))
    );

    let all = info(dir);
    let (mut frames, mut xs) = (vec![], vec![]);
    for s in row {
        let (_, c) = find_clip(&all, &s["clip"]);
        let f = c["start"].as_f64().unwrap() * 29.97;
        assert!((f - f.round()).abs() < 1e-6, "starts on a frame: {c}");
        frames.push(f.round());
        xs.push(c["transform"]["x"].as_f64().unwrap_or(0.0));
        let t = &c["transform"];
        let scale = t["scale"].as_array().unwrap();
        assert_eq!(scale.last().unwrap()["v"], 0.0, "shrinks away: {t}");
        // Gone on the last frame shown, one frame before the clip's end.
        let gone = c["duration"].as_f64().unwrap() - scale.last().unwrap()["t"].as_f64().unwrap();
        assert!((gone * 29.97 - 1.0).abs() < 1e-6, "zero key: {t}");
        assert_eq!(t["rotation"][0]["v"], -12.0, "turns in: {t}");
    }
    assert_eq!(frames, [60.0, 63.0, 66.0], "0.1 s apart, on frames");
    // Centred row, 1.25 sizes apart: 1.25 x 0.2 x 720 px.
    assert_eq!(xs, [-180.0, 0.0, 180.0]);

    // Bad calls say what to do and change nothing.
    let shrink = ["--pop", "loud", "--exit", "shrink"];
    for (args, want) in [
        (&["nosuchsticker"][..], "no sticker called 'nosuchsticker'"),
        (&["heart", "--size", "0"][..], "size 0 is not allowed"),
        (
            &["heart", "--color", "red"][..],
            "color 'red' is not allowed",
        ),
        (
            &[&["heart", "--duration", "0.3"][..], &shrink].concat()[..],
            "at least 16 frames",
        ),
    ] {
        let (good, err) = fw(dir, &[&["sticker", "p.fw.json"][..], args].concat());
        assert!(!good && err.contains(want), "{args:?}: {err}");
    }
    assert_eq!(info(dir), all);
}

#[test]
fn stickers_search_finds_icons_and_emoji_by_name() {
    let tmp = tempfile::tempdir().unwrap();
    let dir = tmp.path();
    let r = json(dir, &["stickers", "--search", "heart", "--limit", "100"]);
    let hits = r["stickers"].as_array().unwrap();
    assert_eq!(
        (hits[0]["name"].as_str(), hits[0]["kind"].as_str()),
        (Some("heart"), Some("icon"))
    );
    assert!(
        hits.iter()
            .any(|h| h["emoji"] == "❤️" && h["built_in"] == true),
        "{r}"
    );
    let r = json(dir, &["stickers", "--search", "fire", "--kind", "emoji"]);
    assert_eq!(r["stickers"][0]["emoji"], "🔥");
    assert!(
        r["stickers"]
            .as_array()
            .unwrap()
            .iter()
            .all(|h| h["kind"] == "emoji")
    );
    let r = json(dir, &["stickers", "--kind", "icon", "--limit", "3"]);
    assert_eq!(r["count"], 3);
    assert!(r["hint"].as_str().unwrap().contains("--limit"), "{r}");
    assert!(r["library"]["icons"].as_u64().unwrap() > 1000, "{r}");
    let r = json(dir, &["stickers", "--search", "qqqzzz"]);
    assert_eq!(r["count"], 0);
    assert!(r["hint"].as_str().unwrap().contains("qqqzzz"), "{r}");
}

#[test]
fn add_places_a_picture_with_x_y_and_scale() {
    let tmp = tempfile::tempdir().unwrap();
    let dir = tmp.path();
    let dot = r#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 10 10"><circle cx="5" cy="5" r="4" fill="red"/></svg>"#;
    std::fs::write(dir.join("dot.svg"), dot).unwrap();
    canvas(dir, "30");
    let r = json(
        dir,
        &[
            "add",
            "p.fw.json",
            "dot.svg",
            "--x",
            "-200",
            "--y",
            "120",
            "--scale",
            "0.5",
        ],
    );
    let clip = r["created"].as_array().unwrap().last().unwrap().clone();
    let (_, c) = find_clip(&info(dir), &clip);
    let t = &c["transform"];
    assert_eq!(
        (t["x"].as_f64(), t["y"].as_f64(), t["scale"].as_f64()),
        (Some(-200.0), Some(120.0), Some(0.5)),
        "{c}"
    );
    let (good, err) = fw(dir, &["add", "p.fw.json", "dot.svg", "--scale", "0"]);
    assert!(!good && err.contains("scale 0 is not allowed"), "{err}");
    if ffmpeg(dir, &["-f", "lavfi", "-i", "sine=d=0.5", "beep.wav"]) {
        let (good, err) = fw(dir, &["add", "p.fw.json", "beep.wav", "--x", "10"]);
        assert!(!good && err.contains("has no picture"), "{err}");
    }
}
