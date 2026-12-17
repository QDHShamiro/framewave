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

/// Marker times, labels and `auto` (written by a tool) in project order.
fn markers(dir: &Path) -> Vec<(f64, String, bool)> {
    json(dir, &["markers", "p.fw.json"])["markers"]
        .as_array()
        .unwrap()
        .iter()
        .map(|m| {
            let label = m["label"].as_str().unwrap_or_default().to_string();
            (m["t"].as_f64().unwrap(), label, m["auto"] == true)
        })
        .collect()
}

#[test]
fn markers_add_remove_clear_and_undo() {
    let tmp = tempfile::tempdir().unwrap();
    let dir = tmp.path();
    json(dir, &["new", "p.fw.json"]);
    let r = json(
        dir,
        &[
            "markers",
            "p.fw.json",
            "--add",
            "2.5:chorus",
            "--add",
            "1",
            "--add",
            "4:section:drop",
        ],
    );
    assert_eq!(r["count"], 3, "{r}");
    let want = [(1.0, ""), (2.5, "chorus"), (4.0, "section:drop")];
    let got = markers(dir);
    assert_eq!(got.len(), 3);
    for ((t, l, auto), (wt, wl)) in got.iter().zip(want) {
        assert_eq!((*t, l.as_str(), *auto), (wt, wl, false));
    }

    // Remove takes the nearest marker within one frame, else says why.
    assert_eq!(
        json(dir, &["markers", "p.fw.json", "--remove", "2.51"])["count"],
        2
    );
    let (good, err) = fw(dir, &["markers", "p.fw.json", "--remove", "3"]);
    assert!(!good && err.contains("within one frame"), "{err}");
    let (good, err) = fw(dir, &["markers", "p.fw.json", "--add", "soon"]);
    assert!(!good && err.contains("T:LABEL"), "{err}");

    // Clear by prefix keeps the rest; undo brings the cleared ones back.
    let r = json(dir, &["markers", "p.fw.json", "--clear", "section:*"]);
    assert_eq!(r["count"], 1, "{r}");
    assert_eq!(markers(dir)[0].0, 1.0);
    ok(dir, &["undo", "p.fw.json"]);
    assert_eq!(markers(dir).len(), 2);
}

#[test]
fn beats_mark_replaces_only_beat_markers() {
    let tmp = tempfile::tempdir().unwrap();
    let dir = tmp.path();
    // 16 s at 120 bpm: a low kick on every beat, a bass line from 8 s.
    let song = "aevalsrc='0.5*sin(2*PI*55*t)*exp(-12*mod(t,0.5))\
                +if(gte(t,8),0.45*sin(2*PI*45*t),0)':s=22050:d=16";
    if !ffmpeg(dir, &["-f", "lavfi", "-i", song, "music.wav"]) {
        eprintln!("skipped: no ffmpeg");
        return;
    }
    json(dir, &["new", "p.fw.json"]);
    // Your own markers stay, also one labelled like the ones beats writes.
    let add = [
        "markers",
        "p.fw.json",
        "--add",
        "0.7:mine",
        "--add",
        "3:drop",
    ];
    json(dir, &add);
    let (good, err) = fw(dir, &["beats", "music.wav", "--mark"]);
    assert!(!good && err.contains("--into"), "{err}");

    let mark = ["beats", "music.wav", "--mark", "--into", "p.fw.json"];
    let b = json(dir, &mark);
    let count = b["count"].as_u64().unwrap() as usize;
    assert!((28..=34).contains(&count), "{b}");
    assert!(b["onsets"].as_array().is_some_and(|o| !o.is_empty()), "{b}");
    assert_eq!(b["marked"]["replaced"], 0, "{b}");
    let is_beat = |l: &str| l == "beat" || l == "downbeat";
    let first = markers(dir);
    assert_eq!(first.iter().filter(|(_, l, _)| is_beat(l)).count(), count);
    assert_eq!(
        first.iter().filter(|(_, l, _)| l == "downbeat").count(),
        b["bars"].as_u64().unwrap() as usize
    );
    let added = b["marked"]["added"].as_u64().unwrap() as usize;
    assert_eq!(first.iter().filter(|m| m.2).count(), added, "{first:?}");
    let mine = |m: &[(f64, String, bool)]| -> Vec<(f64, String)> {
        m.iter()
            .filter(|m| !m.2)
            .map(|(t, l, _)| (*t, l.clone()))
            .collect()
    };
    let want = [(0.7, "mine".to_string()), (3.0, "drop".to_string())];
    assert_eq!(mine(&first), want);

    // A second run replaces its own markers, here 2 s later, and keeps mine.
    let again = json(dir, &[&mark[..], &["--offset", "2"][..]].concat());
    assert_eq!(again["marked"]["replaced"], added, "{again}");
    let moved = markers(dir);
    assert_eq!(moved.len(), first.len());
    assert_eq!(mine(&moved), want);
    let beat_times = |m: &[(f64, String, bool)]| -> Vec<f64> {
        m.iter()
            .filter(|(_, l, _)| is_beat(l))
            .map(|(t, _, _)| *t)
            .collect()
    };
    for (a, b) in beat_times(&first).iter().zip(beat_times(&moved)) {
        assert!((b - a - 2.0).abs() < 1e-6, "{a} -> {b}");
    }
}

#[test]
fn punch_and_shake_key_the_camera() {
    let tmp = tempfile::tempdir().unwrap();
    let dir = tmp.path();
    json(dir, &["new", "p.fw.json"]);
    json(
        dir,
        &["text", "p.fw.json", "Hit", "--at", "1", "--duration", "4"],
    );
    let punch = [
        "punch",
        "p.fw.json",
        "c1",
        "--at",
        "2,3.5",
        "--amount",
        "0.2",
        "--point",
        "0.25,0.75",
    ];
    assert_eq!(json(dir, &punch)["ok"], true);
    let shake = ["shake", "p.fw.json", "c1", "--at", "2", "--speed", "8"];
    assert_eq!(json(dir, &shake)["ok"], true);
    let load = || fw_core::Project::load(&dir.join("p.fw.json")).unwrap();
    let p = load();
    let tr = &p.clip("c1").unwrap().transform;
    assert!((tr.scale.at(1.0) - 1.2).abs() < 1e-9, "punch at timeline 2");
    assert!((tr.scale.at(2.5) - 1.2).abs() < 1e-9, "and at 3.5");
    assert!((tr.anchor_x.at(1.1) - 0.25).abs() < 1e-9);
    assert!((tr.anchor_y.at(1.1) - 0.75).abs() < 1e-9);
    assert!(
        (tr.anchor_x.at(2.0) - 0.5).abs() < 1e-9,
        "anchor back between punches"
    );
    assert!((tr.shake.at(1.0) - 0.015).abs() < 1e-9);
    assert!(tr.shake.at(2.0).abs() < 1e-9, "settled again");
    assert_eq!(tr.shake_speed, 8.0);

    let (good, err) = fw(dir, &["shake", "p.fw.json", "c1", "--at", "9"]);
    assert!(
        !good && err.contains("outside clip c1 (1.000-5.000 s"),
        "{err}"
    );
    let (good, err) = fw(
        dir,
        &["punch", "p.fw.json", "c1", "--at", "2", "--point", "2,0"],
    );
    assert!(!good && err.contains("point is"), "{err}");
    let (good, err) = fw(
        dir,
        &["shake", "p.fw.json", "c1", "--at", "2", "--amount", "1"],
    );
    assert!(!good && err.contains("from 0 to 0.2"), "{err}");

    ok(dir, &["undo", "p.fw.json"]);
    let p = load();
    let tr = &p.clip("c1").unwrap().transform;
    assert!(
        tr.shake.is_const(0.0) && tr.shake_speed == 12.0,
        "undo takes the shake back"
    );
    assert!(tr.scale.is_animated(), "and keeps the punch");
}
