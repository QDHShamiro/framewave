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

/// Writes `talk.mp4`: `secs` seconds of picture and a speech-like tone
/// that sounds while the ffmpeg expression `talking` (of `t`) is 1.
/// False without ffmpeg.
fn talk(dir: &Path, secs: u32, talking: &str) -> bool {
    let picture = format!("testsrc2=s=320x180:r=30:d={secs}");
    let tone = format!("sine=f=440:d={secs},volume='{talking}':eval=frame");
    ffmpeg(
        dir,
        &[
            "-f",
            "lavfi",
            "-i",
            &picture,
            "-f",
            "lavfi",
            "-i",
            &tone,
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
    )
}

/// Volume of the clip that plays `file`: its keys' values, or the one
/// steady level.
fn music_volume(dir: &Path, project: &str, file: &str) -> Vec<f64> {
    let info = json(dir, &["info", project, "--json"]);
    let clip = info["tracks"]
        .as_array()
        .unwrap()
        .iter()
        .flat_map(|t| t["clips"].as_array().unwrap())
        .find(|c| c["src"].as_str().is_some_and(|s| s.ends_with(file)))
        .unwrap_or_else(|| panic!("no clip plays {file}: {info}"));
    match &clip["volume"] {
        Value::Array(keys) => keys.iter().map(|k| k["v"].as_f64().unwrap()).collect(),
        v => vec![v.as_f64().unwrap()],
    }
}

#[test]
fn sound_effects_ducking_and_loudness_through_the_cli() {
    let tmp = tempfile::tempdir().unwrap();
    let dir = tmp.path();
    // 4 s of talk that pauses from 1.5 to 2.5 s.
    if !talk(dir, 4, "if(between(t,1.5,2.5),0,1)") {
        eprintln!("skipped: no ffmpeg");
        return;
    }
    effects_land_on_their_cues(dir);
    music_ducks_under_the_talk(dir);
    mix_is_mastered_to_the_target(dir);
}

/// `sfx`: the kinds, a bare .wav file, and effects placed on their cues.
fn effects_land_on_their_cues(dir: &Path) {
    let list = json(dir, &["sfx", "--list"]);
    let kinds: Vec<&str> = list["kinds"]
        .as_array()
        .unwrap()
        .iter()
        .map(|k| k["kind"].as_str().unwrap())
        .collect();
    assert!(
        kinds.contains(&"whoosh") && kinds.contains(&"beat"),
        "{list}"
    );

    // A .wav target only writes the file: 48 kHz, stereo, 16 bit.
    let w = json(dir, &["sfx", "boom.wav", "boom", "--dur", "0.5"]);
    assert_eq!(w["duration"], 0.5);
    let wav = std::fs::read(dir.join("boom.wav")).unwrap();
    assert_eq!((&wav[..4], &wav[8..16]), (&b"RIFF"[..], &b"WAVEfmt "[..]));
    assert_eq!(u32::from_le_bytes(wav[24..28].try_into().unwrap()), 48_000);
    assert_eq!(wav.len(), 44 + 24_000 * 4);

    // Effects land their hit on each cue, on a free effect track.
    json(dir, &["new", "p.fw.json", "--media", "talk.mp4"]);
    let (good, err) = fw(dir, &["sfx", "p.fw.json", "whoosh"]);
    assert!(!good && err.contains("--at is missing"), "{err}");
    let r = json(dir, &["sfx", "p.fw.json", "whoosh", "--at", "1,2.5"]);
    let file = &r["files"][0];
    assert_eq!(file["reused"], false, "{r}");
    assert!(dir.join(file["file"].as_str().unwrap()).is_file(), "{r}");
    let hit = file["hit"].as_f64().unwrap();
    let placed = r["placed"].as_array().unwrap();
    for (p, at) in placed.iter().zip([1.0, 2.5]) {
        let lands = p["start"].as_f64().unwrap() + hit - p["in"].as_f64().unwrap();
        assert!((lands - at).abs() < 1e-3, "{r}");
        assert_eq!(p["track"], "a1", "{r}");
    }
    // The same sound again reuses its file; a1 is busy, so a2 is made.
    let again = json(dir, &["sfx", "p.fw.json", "whoosh", "--at", "1,2.5"]);
    assert_eq!(again["files"][0]["reused"], true, "{again}");
    assert!(again["placed"][0]["track"] == "a2" && again["placed"][1]["track"] == "a2");
    assert_eq!(std::fs::read_dir(dir.join("sfx")).unwrap().count(), 1);
}

/// `duck`: the beat song is music on its own track and dips under the
/// talk; ducking again changes nothing, and a failed duck keeps the dips.
fn music_ducks_under_the_talk(dir: &Path) {
    let song = json(
        dir,
        &[
            "sfx",
            "p.fw.json",
            "beat",
            "--bars",
            "6",
            "--drop",
            "2",
            "--bpm",
            "160",
        ],
    );
    assert_eq!(song["placed"][0]["track"], "a3", "{song}");
    assert_eq!(song["placed"][0]["start"], 0.0, "{song}");
    let d = json(dir, &["duck", "p.fw.json"]);
    assert_eq!(d["music"][0], song["placed"][0]["clip"], "{d}");
    assert_eq!(d["voice"], serde_json::json!(["v1"]), "{d}");
    let dips = d["dips"].as_array().unwrap();
    assert_eq!(dips.len(), 2, "{d}");
    let edge = |i: usize, j: usize| dips[i][j].as_f64().unwrap();
    assert!(
        (edge(0, 1) - 1.5).abs() < 0.1 && (edge(1, 0) - 2.5).abs() < 0.1,
        "{d}"
    );
    let info = json(dir, &["info", "p.fw.json", "--json"]);
    let a3 = &info["tracks"].as_array().unwrap()[3];
    let keys = a3["clips"][0]["volume"].as_array().unwrap();
    let low = keys
        .iter()
        .map(|k| k["v"].as_f64().unwrap())
        .fold(1.0, f64::min);
    assert!((low - 0.25119).abs() < 1e-4, "{a3}");
    // Ducking again finds the same dips and changes nothing; --voice may
    // come before the project, as clap's usage line puts it.
    let twice = json(dir, &["duck", "p.fw.json"]);
    assert!(twice.get("changed").is_none(), "{twice}");
    let named = json(dir, &["duck", "--voice", "v1", "p.fw.json"]);
    assert!(named.get("changed").is_none(), "{named}");
    let (good, err) = fw(dir, &["duck", "p.fw.json", "--music", "nope"]);
    assert!(!good && err.contains("a3 (beat-"), "{err}");
    // No speech at that level is an error, so the dips stay as they are.
    let saved = std::fs::read_to_string(dir.join("p.fw.json")).unwrap();
    let (good, err) = fw(dir, &["duck", "p.fw.json", "--threshold", "-1"]);
    assert!(
        !good && err.contains("no speech found on v1") && err.contains("--threshold"),
        "{err}"
    );
    for bad in ["10", "nan"] {
        let (good, err) = fw(dir, &["duck", "p.fw.json", "--threshold", bad]);
        assert!(!good && err.contains("use -90 to -1"), "{err}");
    }
    let now = std::fs::read_to_string(dir.join("p.fw.json")).unwrap();
    assert_eq!(now, saved, "a failed duck changed the project");
}

/// `loudness` of a file and of the project mix, and a render mastered
/// to a target.
fn mix_is_mastered_to_the_target(dir: &Path) {
    let m = json(dir, &["loudness", "talk.mp4"]);
    let lufs = m["lufs"].as_f64().unwrap();
    assert!((-30.0..-12.0).contains(&lufs), "{m}");
    assert!(m["true_peak"].as_f64().unwrap() < 0.0, "{m}");
    json(
        dir,
        &[
            "apply",
            "p.fw.json",
            r#"[{"op":"set_settings","loudness":-14}]"#,
        ],
    );
    let mix = json(dir, &["loudness", "p.fw.json"]);
    assert_eq!(mix["target_lufs"], -14.0, "{mix}");

    if json(dir, &["doctor"])["gpu"].is_null() {
        eprintln!("skipped render step: no GPU");
        return;
    }
    // --loudness overrides the project's -14 for this export only.
    let r = json(
        dir,
        &[
            "render",
            "p.fw.json",
            "-o",
            "out.mp4",
            "--scale",
            "0.5",
            "--to",
            "4",
            "--loudness",
            "-10.5",
        ],
    );
    let out = &r["loudness"]["output"];
    assert!((out["lufs"].as_f64().unwrap() + 10.5).abs() < 0.5, "{r}");
    assert!(out["true_peak"].as_f64().unwrap() <= -1.3, "{r}");
    let file = json(dir, &["loudness", "out.mp4"]);
    assert!(
        (file["lufs"].as_f64().unwrap() + 10.5).abs() < 0.5,
        "{file}"
    );
    assert!(file["true_peak"].as_f64().unwrap() <= -1.3, "{file}");
    let encoded = r["loudness"]["encoded"]["lufs"].as_f64().unwrap();
    assert!(
        (encoded - file["lufs"].as_f64().unwrap()).abs() < 0.05,
        "{r}"
    );
}

#[test]
fn social_ducks_its_music_after_the_look() {
    let tmp = tempfile::tempdir().unwrap();
    let dir = tmp.path();
    // 12 s of talk in four phrases.
    let phrases = "between(t,0.5,2)+between(t,3,5)+between(t,6,8.5)+between(t,9.5,11.5)";
    if !talk(dir, 12, phrases) {
        eprintln!("skipped: no ffmpeg");
        return;
    }
    json(
        dir,
        &["sfx", "music.wav", "beat", "--bars", "8", "--drop", "3"],
    );
    let social = |project: &str, more: &[&str]| {
        let mut args = vec!["social", project, "--music", "music.wav", "--no-reframe"];
        args.extend(["--no-silence", "--no-captions", "--no-fillers"]);
        args.extend(more);
        json(dir, &args)
    };
    json(dir, &["new", "p.fw.json", "--media", "talk.mp4"]);
    json(dir, &["new", "q.fw.json", "--media", "talk.mp4"]);

    // A transcript from before the look, whose speed curves move the
    // speech: social hears the speech instead of trusting the old words.
    let state = dir.join(".framewave").join("p");
    std::fs::create_dir_all(&state).unwrap();
    let words: Vec<Value> = [(0.5, 2.0), (3.0, 5.0), (6.0, 8.5), (9.5, 11.5)]
        .iter()
        .map(|(start, end)| serde_json::json!({ "text": "talk", "start": start, "end": end }))
        .collect();
    let transcript = serde_json::json!({ "language": "en", "words": words });
    std::fs::write(state.join("transcript.json"), transcript.to_string()).unwrap();
    let r = social("p.fw.json", &["--look", "montage", "--music-volume", "0.3"]);
    let steps = &r["steps"];
    assert!(steps["look"]["bpm"].as_f64().is_some(), "{r}");
    assert_eq!(steps["duck"]["speech_from"], "audio", "{r}");
    assert!(steps["duck"]["dips"].as_u64().unwrap() >= 2, "{r}");
    let keys = music_volume(dir, "p.fw.json", "music.wav");
    let (low, high) = keys
        .iter()
        .fold((1.0, 0.0), |(l, h), &v| (v.min(l), v.max(h)));
    assert!(
        (high - 0.3).abs() < 1e-4 && (low - 0.3 * 0.25119).abs() < 1e-4,
        "{keys:?}"
    );
    // So a fresh duck hears the same speech and changes nothing.
    std::fs::remove_file(state.join("transcript.json")).unwrap();
    let again = json(dir, &["duck", "p.fw.json"]);
    assert!(again.get("changed").is_none(), "{again}");

    // --no-duck keeps the music steady at its level.
    let r = social("q.fw.json", &["--no-duck"]);
    assert!(r["steps"].get("duck").is_none(), "{r}");
    assert_eq!(music_volume(dir, "q.fw.json", "music.wav"), [0.18]);
    let (good, err) = fw(dir, &["social", "q.fw.json", "--music-volume", "2"]);
    assert!(!good && err.contains("use 0 to 1"), "{err}");
}

#[test]
fn hand_edited_loudness_stops_the_render() {
    let tmp = tempfile::tempdir().unwrap();
    let dir = tmp.path();
    json(dir, &["new", "p.fw.json"]);
    assert_eq!(json(dir, &["validate", "p.fw.json"])["ok"], true);
    // Values set_settings refuses, typed into the file by hand.
    let path = dir.join("p.fw.json");
    let mut p: Value = serde_json::from_str(&std::fs::read_to_string(&path).unwrap()).unwrap();
    p["settings"]["loudness"] = 3.0.into();
    p["settings"]["true_peak"] = 4.0.into();
    std::fs::write(&path, p.to_string()).unwrap();
    let v = json(dir, &["validate", "p.fw.json"]);
    assert_eq!(v["ok"], false, "{v}");
    let found = v.to_string();
    assert!(
        found.contains("settings.loudness 3 is out of range: use -40 to -5 LUFS")
            && found.contains("settings.true_peak 4 is out of range: use -9 to 0 dBTP"),
        "{v}"
    );
    let (good, err) = fw(dir, &["render", "p.fw.json", "-o", "out.mp4"]);
    assert!(
        !good && err.contains("project has errors") && err.contains("settings.true_peak 4"),
        "{err}"
    );
    assert!(!dir.join("out.mp4").exists());
}
