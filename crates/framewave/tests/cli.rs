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
