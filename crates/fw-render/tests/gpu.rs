//! Real GPU tests. They skip themselves when there is no GPU adapter or no
//! ffmpeg (CI without a GPU still runs the CPU tests of the other crates).

use std::path::Path;
use std::process::Command;
use std::sync::{Mutex, MutexGuard};

use fw_core::Project;
use fw_media::{EncodeOptions, proc};
use fw_render::{ExportOptions, RenderOptions, Renderer, export};

/// One GPU test at a time: software Vulkan (lavapipe in CI) can crash when
/// several devices are created in parallel.
fn gpu_lock() -> MutexGuard<'static, ()> {
    static GPU: Mutex<()> = Mutex::new(());
    GPU.lock().unwrap_or_else(|e| e.into_inner())
}

fn renderer(base: &Path) -> Option<Renderer> {
    match Renderer::new(
        base,
        RenderOptions {
            lookahead: 0.0,
            ..Default::default()
        },
    ) {
        Ok(r) => Some(r),
        Err(e) => {
            eprintln!("skipped: no GPU ({e:#})");
            None
        }
    }
}

fn have_ffmpeg() -> bool {
    Command::new(proc::ffmpeg_path())
        .arg("-version")
        .output()
        .is_ok_and(|o| o.status.success())
}

fn px(data: &[u8], w: u32, x: u32, y: u32) -> [u8; 4] {
    let i = ((y * w + x) * 4) as usize;
    [data[i], data[i + 1], data[i + 2], data[i + 3]]
}

fn near(a: [u8; 4], b: [u8; 4], tol: i32) -> bool {
    a.iter()
        .zip(b)
        .all(|(x, y)| (*x as i32 - y as i32).abs() <= tol)
}

fn project(json: &str) -> Project {
    let mut p = Project::from_json(json).unwrap();
    p.normalize();
    p
}

#[test]
fn colors_blend_and_transform() {
    let _gpu = gpu_lock();
    let dir = tempfile::tempdir().unwrap();
    let Some(mut r) = renderer(dir.path()) else {
        return;
    };
    let p = project(
        r##"{"settings":{"width":64,"height":36,"fps":30},"tracks":[
          {"id":"v1","kind":"video","clips":[{"start":0,"duration":2,"color":"#ff0000"}]},
          {"id":"v2","kind":"video","clips":[{"start":0,"duration":2,"color":"#0000ff",
             "transform":{"scale":0.5,"opacity":0.5}}]}]}"##,
    );
    let (w, h, data) = r.frame_rgba(&p, 0.5).unwrap();
    assert_eq!((w, h), (64, 36));
    assert!(
        near(px(&data, w, 1, 1), [255, 0, 0, 255], 2),
        "corner {:?}",
        px(&data, w, 1, 1)
    );
    let c = px(&data, w, 32, 18);
    assert!(near(c, [128, 0, 128, 255], 3), "center {c:?}");
    assert!(r.warnings.is_empty(), "{:?}", r.warnings);
}

#[test]
fn text_and_effects_draw() {
    let _gpu = gpu_lock();
    let dir = tempfile::tempdir().unwrap();
    let Some(mut r) = renderer(dir.path()) else {
        return;
    };
    let p = project(
        r##"{"settings":{"width":320,"height":180,"fps":30},"tracks":[
          {"id":"v1","kind":"video","clips":[{"start":0,"duration":2,
             "text":{"content":"HELLO","size":60,"outline":"#000000","outline_width":4},
             "effects":[{"plugin":"glow","params":{"intensity":1.0}},{"plugin":"shake"}]}]}]}"##,
    );
    let (w, h, data) = r.frame_rgba(&p, 0.3).unwrap();
    let bright = data
        .as_chunks::<4>()
        .0
        .iter()
        .filter(|p| p[0] > 200 && p[1] > 200 && p[2] > 200)
        .count();
    assert!(bright > 300, "text missing: {bright} white pixels");
    assert!(near(px(&data, w, 2, h - 2), [0, 0, 0, 255], 2));
    assert!(r.warnings.is_empty(), "{:?}", r.warnings);
}

#[test]
fn pack_i420_levels_odd_half_height() {
    let _gpu = gpu_lock();
    let dir = tempfile::tempdir().unwrap();
    let Some(mut r) = renderer(dir.path()) else {
        return;
    };
    // 38 / 2 = 19 chroma rows: the case that breaks naive packing (like 1350).
    let p = project(
        r##"{"settings":{"width":64,"height":38,"fps":30},"tracks":[
          {"id":"v1","kind":"video","clips":[{"start":0,"duration":1,"color":"#ffffff",
             "transform":{"crop":[0.5,0,0,0]}}]}]}"##,
    );
    let f = r.frame_i420(&p, 0.0).unwrap();
    let (w, h) = (64usize, 38usize);
    assert_eq!(f.len(), w * h * 3 / 2);
    assert!((f[0] as i32 - 16).abs() <= 1, "black Y {}", f[0]);
    assert!((f[w - 1] as i32 - 235).abs() <= 1, "white Y {}", f[w - 1]);
    let u = &f[w * h..w * h + w * h / 4];
    assert!(
        u.iter().all(|&v| (v as i32 - 128).abs() <= 1),
        "grey has no chroma"
    );
    let last_row = &f[(h - 1) * w..h * w];
    assert!((last_row[w - 1] as i32 - 235).abs() <= 1);
}

#[test]
fn export_video_with_transition_and_audio() {
    let _gpu = gpu_lock();
    if !have_ffmpeg() {
        eprintln!("skipped: no ffmpeg");
        return;
    }
    let dir = tempfile::tempdir().unwrap();
    if renderer(dir.path()).is_none() {
        return;
    }
    let src = dir.path().join("in.mp4");
    let ok = proc::ffmpeg()
        .args([
            "-y",
            "-f",
            "lavfi",
            "-i",
            "testsrc2=s=320x240:r=30:d=3",
            "-f",
            "lavfi",
            "-i",
            "sine=f=440:d=3",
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
    let p = project(
        r##"{"settings":{"width":360,"height":640,"fps":30},"tracks":[
          {"id":"v1","kind":"video","clips":[
            {"start":0,"duration":1,"src":"in.mp4","transform":{"fit":"cover"}},
            {"start":1,"duration":1,"src":"in.mp4","in":1.5,
             "transition":{"plugin":"whip","duration":0.4},
             "effects":[{"plugin":"grade","params":{"saturation":1.4}}]}]},
          {"id":"v2","kind":"video","clips":[{"start":0.2,"duration":1.5,
             "text":{"content":"framewave","size":48,"outline":"#000000","outline_width":3}}]}]}"##,
    );
    let out = dir.path().join("out.mp4");
    let opts = ExportOptions {
        encode: EncodeOptions {
            hardware: false,
            ..Default::default()
        },
        ..Default::default()
    };
    let mut calls = 0;
    let rep = export(&p, dir.path(), &out, &opts, &mut |_, _| {
        calls += 1;
        true
    })
    .unwrap();
    assert_eq!(rep.frames, 60);
    assert!(calls >= 60);
    assert!(rep.audio, "audio track missing");
    assert!(rep.warnings.is_empty(), "{:?}", rep.warnings);
    let info = fw_media::probe(&out).unwrap();
    assert_eq!((info.width, info.height), (360, 640));
    assert!(info.has_audio);
    assert!(
        (info.duration - 2.0).abs() < 0.1,
        "duration {}",
        info.duration
    );
    eprintln!(
        "export: {:.1} fps, {:.2}x realtime, {} on {}",
        rep.fps, rep.realtime, rep.encoder, rep.gpu
    );
    let leftovers: Vec<_> = std::fs::read_dir(dir.path())
        .unwrap()
        .filter_map(|e| e.ok())
        .filter(|e| e.file_name().to_string_lossy().contains(".fw-"))
        .collect();
    assert!(leftovers.is_empty(), "temp files left behind");
}

#[test]
fn in_out_and_loop_animations_move_the_clip() {
    let _gpu = gpu_lock();
    let dir = tempfile::tempdir().unwrap();
    let Some(mut r) = renderer(dir.path()) else {
        return;
    };
    let p = project(
        r##"{"settings":{"width":64,"height":36,"fps":30},"tracks":[
          {"id":"v1","kind":"video","clips":[{"start":0,"duration":4,"color":"#ff0000"}]},
          {"id":"v2","kind":"video","clips":[{"start":0,"duration":4,"color":"#0000ff",
             "transform":{"scale":0.5},
             "animate":{"in":{"preset":"slide_left","duration":1},
                        "out":{"preset":"blur","duration":1},
                        "loop":{"preset":"pulse"}}}]}]}"##,
    );
    let center = |r: &mut Renderer, t| {
        let (w, _, data) = r.frame_rgba(&p, t).unwrap();
        px(&data, w, 32, 18)
    };
    let c = center(&mut r, 0.0);
    assert!(
        near(c, [255, 0, 0, 255], 2),
        "still off screen at 0 s: {c:?}"
    );
    let c = center(&mut r, 2.0);
    assert!(near(c, [0, 0, 255, 255], 2), "in place at 2 s: {c:?}");
    let c = center(&mut r, 3.97);
    assert!(c[0] > 150, "faded out at the end: {c:?}");
    assert!(r.warnings.is_empty(), "{:?}", r.warnings);
}

#[test]
fn karaoke_text_renders_highlight() {
    let _gpu = gpu_lock();
    let dir = tempfile::tempdir().unwrap();
    let Some(mut r) = renderer(dir.path()) else {
        return;
    };
    let p = project(
        r##"{"settings":{"width":320,"height":180,"fps":30},"tracks":[
          {"id":"v1","kind":"video","clips":[{"start":0,"duration":2,
             "text":{"content":"HEY YOU","size":60,
                     "anim":{"style":"karaoke","times":[0,1]}}}]}]}"##,
    );
    let yellow = |r: &mut Renderer, t| {
        let (_, _, data) = r.frame_rgba(&p, t).unwrap();
        data.as_chunks::<4>()
            .0
            .iter()
            .filter(|p| p[0] > 200 && p[1] > 150 && p[2] < 80)
            .count()
    };
    assert!(yellow(&mut r, 0.5) > 100);
    assert!(yellow(&mut r, 1.5) > 100);
    assert!(r.warnings.is_empty(), "{:?}", r.warnings);
}

/// Background colour `bg` with one full-frame colour clip on top using
/// `blend`; returns the centre pixel.
fn blended(r: &mut Renderer, bg: &str, top: &str, blend: &str) -> [u8; 4] {
    let p = project(&format!(
        r##"{{"settings":{{"width":32,"height":18,"fps":30}},"tracks":[
          {{"id":"v1","kind":"video","clips":[{{"start":0,"duration":1,"color":"{bg}"}}]}},
          {{"id":"v2","kind":"video","clips":[{{"start":0,"duration":1,"color":"{top}","blend":"{blend}"}}]}}]}}"##
    ));
    let (w, _, data) = r.frame_rgba(&p, 0.5).unwrap();
    px(&data, w, 16, 9)
}

#[test]
fn blend_modes_mix_with_the_canvas() {
    let _gpu = gpu_lock();
    let dir = tempfile::tempdir().unwrap();
    let Some(mut r) = renderer(dir.path()) else {
        return;
    };
    let bg = "#804020";
    let cases = [
        ("difference", "#ffffff", [127, 191, 223, 255]),
        ("exclusion", "#ffffff", [127, 191, 223, 255]),
        ("darken", "#606060", [96, 64, 32, 255]),
        ("lighten", "#606060", [128, 96, 96, 255]),
        ("hard_light", "#000000", [0, 0, 0, 255]),
        ("color_dodge", "#000000", [128, 64, 32, 255]),
        ("color_burn", "#ffffff", [128, 64, 32, 255]),
        ("overlay", "#ffffff", [255, 129, 65, 255]),
        ("soft_light", "#808080", [128, 64, 32, 255]),
    ];
    for (mode, top, want) in cases {
        let got = blended(&mut r, bg, top, mode);
        assert!(near(got, want, 3), "{mode}: {got:?} want {want:?}");
    }
    // The old fixed-function modes still work next to the shader ones.
    assert!(near(
        blended(&mut r, bg, "#ffffff", "multiply"),
        [128, 64, 32, 255],
        2
    ));
    assert!(r.warnings.is_empty(), "{:?}", r.warnings);
}

#[test]
fn mask_and_keys_cut_out_the_layer() {
    let _gpu = gpu_lock();
    let dir = tempfile::tempdir().unwrap();
    let Some(mut r) = renderer(dir.path()) else {
        return;
    };
    let on_red = |fx: &str, color: &str| {
        project(&format!(
            r##"{{"settings":{{"width":64,"height":36,"fps":30}},"tracks":[
              {{"id":"v1","kind":"video","clips":[{{"start":0,"duration":1,"color":"#ff0000"}}]}},
              {{"id":"v2","kind":"video","clips":[{{"start":0,"duration":1,"color":"{color}","effects":[{fx}]}}]}}]}}"##
        ))
    };
    let red = [255, 0, 0, 255];
    // Green screen keyed out: red shows through.
    let (w, _, d) = r
        .frame_rgba(&on_red(r#"{"plugin":"chroma_key"}"#, "#00ff00"), 0.5)
        .unwrap();
    assert!(
        near(px(&d, w, 32, 18), red, 3),
        "green {:?}",
        px(&d, w, 32, 18)
    );
    // A skin tone stays.
    let (w, _, d) = r
        .frame_rgba(&on_red(r#"{"plugin":"chroma_key"}"#, "#e0a080"), 0.5)
        .unwrap();
    assert!(
        near(px(&d, w, 32, 18), [224, 160, 128, 255], 4),
        "skin {:?}",
        px(&d, w, 32, 18)
    );
    // Black keyed out by luma.
    let (w, _, d) = r
        .frame_rgba(&on_red(r#"{"plugin":"luma_key"}"#, "#000000"), 0.5)
        .unwrap();
    assert!(near(px(&d, w, 32, 18), red, 3));
    // Ellipse mask: blue inside, red in the corner; inverted the other way.
    let mask = r#"{"plugin":"mask","params":{"shape":1,"width":0.5,"height":0.5}}"#;
    let (w, _, d) = r.frame_rgba(&on_red(mask, "#0000ff"), 0.5).unwrap();
    assert!(near(px(&d, w, 32, 18), [0, 0, 255, 255], 3));
    assert!(near(px(&d, w, 2, 2), red, 3));
    let inv = r#"{"plugin":"mask","params":{"shape":1,"width":0.5,"height":0.5,"invert":1}}"#;
    let (w, _, d) = r.frame_rgba(&on_red(inv, "#0000ff"), 0.5).unwrap();
    assert!(near(px(&d, w, 32, 18), red, 3));
    assert!(near(px(&d, w, 2, 2), [0, 0, 255, 255], 3));
    assert!(r.warnings.is_empty(), "{:?}", r.warnings);
}

#[test]
fn motion_blur_smears_fast_moves_only() {
    let _gpu = gpu_lock();
    let dir = tempfile::tempdir().unwrap();
    let Some(mut r) = renderer(dir.path()) else {
        return;
    };
    // A 40x10 white bar crossing the canvas at 3000 px/s: 50 px per
    // 180-degree shutter at 30 fps.
    let json = |settings: &str, clip: &str| {
        project(&format!(
            r##"{{"settings":{{"width":400,"height":100,"fps":30{settings}}},"tracks":[
              {{"id":"v1","kind":"video","clips":[{{"start":0,"duration":1,"color":"#ffffff"{clip},
                 "transform":{{"scale":0.1,"x":[{{"t":0,"v":-600}},{{"t":0.4,"v":600}}]}}}}]}}]}}"##
        ))
    };
    let probe = |r: &mut Renderer, p: &Project| {
        let (w, _, data) = r.frame_rgba(p, 0.2).unwrap();
        (px(&data, w, 200, 50)[0], px(&data, w, 230, 50)[0])
    };
    let (mid, trail) = probe(&mut r, &json("", ""));
    assert!(
        (185..=225).contains(&mid),
        "centre covered 80% of the shutter: {mid}"
    );
    assert!((45..=110).contains(&trail), "smear past the edge: {trail}");
    let sharp = [
        json(r#","motion_blur":{"on":false}"#, ""),
        json("", r#","motion_blur":false"#),
    ];
    for p in &sharp {
        assert_eq!(probe(&mut r, p), (255, 0), "no blur when switched off");
    }
    let still = project(
        r##"{"settings":{"width":400,"height":100,"fps":30},"tracks":[
          {"id":"v1","kind":"video","clips":[{"start":0,"duration":1,"color":"#ffffff",
             "transform":{"scale":0.1}}]}]}"##,
    );
    assert_eq!(probe(&mut r, &still), (255, 0), "still clips stay sharp");
    assert!(r.warnings.is_empty(), "{:?}", r.warnings);
}

/// Adds a test effect whose `effect(uv)` body is `body`.
fn add_effect(r: &mut Renderer, id: &str, body: &str) {
    let toml = format!("id = \"{id}\"\nkind = \"effect\"\n");
    let src = format!("fn effect(uv: vec2<f32>) -> vec4<f32> {{\n    {body}\n}}\n");
    let plugin = fw_plugins::Plugin::parse(&toml, src, format!("test:{id}")).unwrap();
    r.registry.plugins.insert(id.to_string(), plugin);
}

/// Paints the left half of a layer red and the right half blue.
const HALVES: &str = "if (uv.x < 0.5) { return vec4<f32>(1.0, 0.0, 0.0, 1.0); }
    return vec4<f32>(0.0, 0.0, 1.0, 1.0);";

/// One full-frame layer painted by the test effect `effect`, with the
/// transform fields `transform`, on a 320x180 black canvas.
fn painted(effect: &str, transform: &str) -> Project {
    project(&format!(
        r##"{{"settings":{{"width":320,"height":180,"fps":30}},"tracks":[
          {{"id":"v1","kind":"video","clips":[{{"start":0,"duration":2,"color":"#ffffff",
             "effects":[{{"plugin":"{effect}"}}],"transform":{{{transform}}}}}]}}]}}"##
    ))
}

/// `r`, `g`, `b`, `k` (black) or `?` for a pixel in between.
fn hue(p: [u8; 4]) -> char {
    match p {
        [r, g, b, _] if r > 200 && g < 50 && b < 50 => 'r',
        [r, g, b, _] if r < 50 && g > 200 && b < 50 => 'g',
        [r, g, b, _] if r < 50 && g < 50 && b > 200 => 'b',
        [r, g, b, _] if r < 50 && g < 50 && b < 50 => 'k',
        _ => '?',
    }
}

/// Hues of the pixels at `points` in the frame of `p` at 0.5 s.
fn hues(r: &mut Renderer, p: &Project, points: &[(u32, u32)]) -> String {
    let (w, _, d) = r.frame_rgba(p, 0.5).unwrap();
    points.iter().map(|&(x, y)| hue(px(&d, w, x, y))).collect()
}

#[test]
fn zooms_keep_the_anchor_in_place() {
    let _gpu = gpu_lock();
    let dir = tempfile::tempdir().unwrap();
    let Some(mut r) = renderer(dir.path()) else {
        return;
    };
    add_effect(&mut r, "halves", HALVES);
    // The layer sits 80 px left, so its right edge is at x = 240 and red
    // meets blue (its centre) at x = 80.
    let points = [(40, 90), (236, 90), (244, 90)];
    let mut at = |transform: &str| hues(&mut r, &painted("halves", transform), &points);
    assert_eq!(at(r#""x":-80"#), "rbk");
    assert_eq!(
        at(r#""x":-80,"scale":2,"anchor_x":1,"anchor_y":0.5"#),
        "bbk",
        "the right edge stays while the centre moves out left"
    );
    assert_eq!(
        at(r#""x":-80,"scale":2"#),
        "rbb",
        "no anchor: grows both ways"
    );
    assert!(r.warnings.is_empty(), "{:?}", r.warnings);
}

#[test]
fn rotation_turns_around_the_anchor() {
    let _gpu = gpu_lock();
    let dir = tempfile::tempdir().unwrap();
    let Some(mut r) = renderer(dir.path()) else {
        return;
    };
    add_effect(&mut r, "halves", HALVES);
    // Anchor on the right edge midpoint, which sits at the canvas centre
    // (160, 90). A quarter turn clockwise swings the layer up above it.
    let points = [(156, 86), (100, 90), (160, 30), (175, 70)];
    let base = r#""x":-160,"scale":0.25,"anchor_x":1,"anchor_y":0.5"#;
    let flat = hues(&mut r, &painted("halves", base), &points);
    assert_eq!(flat, "brkk");
    let turned = format!(r#"{base},"rotation":90"#);
    let turned = hues(&mut r, &painted("halves", &turned), &points);
    assert_eq!(turned, "bkrb", "blue still touches the anchor");
    assert!(r.warnings.is_empty(), "{:?}", r.warnings);
}

#[test]
fn shake_moves_the_frame_only_while_it_runs() {
    let _gpu = gpu_lock();
    let dir = tempfile::tempdir().unwrap();
    let Some(mut r) = renderer(dir.path()) else {
        return;
    };
    add_effect(&mut r, "ramp", "return vec4<f32>(uv.x, uv.y, 0.5, 1.0);");
    let still = painted("ramp", "");
    let zero = painted(
        "ramp",
        r#""shake":[{"t":0,"v":0},{"t":2,"v":0}],"shake_speed":30,"shake_rotation":5"#,
    );
    let hit = painted(
        "ramp",
        r#""shake":[{"t":0,"v":0,"ease":"hold"},{"t":0.4,"v":0},
            {"t":0.5,"v":0.015,"ease":"out"},{"t":0.85,"v":0}]"#,
    );
    let mut frame = |p: &Project, t: f64| r.frame_rgba(p, t).unwrap().2;
    for t in [0.2, 0.5, 1.0] {
        assert!(frame(&still, t) == frame(&zero, t), "zero shake moved {t}");
    }
    assert!(
        frame(&still, 0.2) == frame(&hit, 0.2),
        "moved before the hit"
    );
    let (a, b) = (frame(&still, 0.5), frame(&hit, 0.5));
    let moved = a
        .as_chunks::<4>()
        .0
        .iter()
        .zip(b.as_chunks::<4>().0)
        .filter(|(x, y)| !near(**x, **y, 2))
        .count();
    assert!(moved > 320 * 180 / 4, "the hit moved only {moved} pixels");
    assert!(frame(&still, 1.0) == frame(&hit, 1.0), "did not settle");
}

#[test]
fn plugins_see_the_beat_and_the_bar() {
    let _gpu = gpu_lock();
    let dir = tempfile::tempdir().unwrap();
    let Some(mut r) = renderer(dir.path()) else {
        return;
    };
    add_effect(
        &mut r,
        "pulse",
        "return vec4<f32>(fw.beat, fw.bar, 0.0, 1.0);",
    );
    // The clip starts at 0.5, so its own time is not the timeline's.
    let p = project(
        r##"{"settings":{"width":64,"height":36,"fps":30},
          "markers":[{"t":0,"label":"downbeat"},{"t":1,"label":"beat"},
                     {"t":2,"label":"downbeat"},{"t":3,"label":"beat"}],
          "tracks":[{"id":"v1","kind":"video","clips":[{"start":0.5,"duration":3.5,
             "color":"#000000","effects":[{"plugin":"pulse"}]}]}]}"##,
    );
    let mut at = |p: &Project, t: f64| {
        let (w, _, d) = r.frame_rgba(p, t).unwrap();
        px(&d, w, 32, 18)
    };
    // beat: 3/4 and 1/2 through a beat; bar: 3/8 and 3/4 through the
    // two-beat bar; both 0 after the last marker of their kind.
    for (t, want) in [
        (0.75, [191, 96, 0, 255]),
        (1.5, [128, 191, 0, 255]),
        (3.5, [0, 0, 0, 255]),
    ] {
        let got = at(&p, t);
        assert!(near(got, want, 2), "at {t}: {got:?}, want {want:?}");
    }
    // A beat on frame 58 of a clip from 0.9 s: start + (t - start) lands
    // one ulp before the marker, which must not read as the end of the
    // beat before it.
    let on = 58.0 / 30.0;
    let p = project(&format!(
        r##"{{"settings":{{"width":64,"height":36,"fps":30}},
          "markers":[{{"t":0,"label":"beat"}},{{"t":{on},"label":"beat"}},{{"t":4,"label":"beat"}}],
          "tracks":[{{"id":"v1","kind":"video","clips":[{{"start":0.9,"duration":3,
             "color":"#000000","effects":[{{"plugin":"pulse"}}]}}]}}]}}"##
    ));
    assert!(0.9 + (on - 0.9) < on, "the case this test is about");
    let got = at(&p, on);
    assert!(near(got, [0, 0, 0, 255], 2), "on the beat: {got:?}");
    assert!(r.warnings.is_empty(), "{:?}", r.warnings);
}

/// Adds a test transition whose `transition(uv, progress)` body is `body`.
fn add_transition(r: &mut Renderer, id: &str, body: &str) {
    let toml = format!("id = \"{id}\"\nkind = \"transition\"\n");
    let src =
        format!("fn transition(uv: vec2<f32>, progress: f32) -> vec4<f32> {{\n    {body}\n}}\n");
    let plugin = fw_plugins::Plugin::parse(&toml, src, format!("test:{id}")).unwrap();
    r.registry.plugins.insert(id.to_string(), plugin);
}

#[test]
fn transitions_see_the_beat_and_the_bar() {
    let _gpu = gpu_lock();
    let dir = tempfile::tempdir().unwrap();
    let Some(mut r) = renderer(dir.path()) else {
        return;
    };
    add_transition(
        &mut r,
        "pulse",
        "return vec4<f32>(fw.beat, fw.bar, 0.0, 1.0);",
    );
    // The transition runs from 1.5 to 2.5 s; its own time starts there.
    let p = project(
        r##"{"settings":{"width":64,"height":36,"fps":30},
          "markers":[{"t":0,"label":"downbeat"},{"t":1,"label":"beat"},
                     {"t":2,"label":"downbeat"},{"t":3,"label":"beat"},
                     {"t":4,"label":"downbeat"}],
          "tracks":[{"id":"v1","kind":"video","clips":[
            {"id":"a","start":0,"duration":2,"color":"#ffffff"},
            {"id":"b","start":2,"duration":2,"color":"#ffffff",
             "transition":{"plugin":"pulse","duration":1}}]}]}"##,
    );
    // beat: 3/4 and 1/4 through a beat; bar: 7/8 and 1/8 through a bar.
    for (t, want) in [(1.75, [191, 223, 0, 255]), (2.25, [64, 32, 0, 255])] {
        let (w, _, d) = r.frame_rgba(&p, t).unwrap();
        let got = px(&d, w, 32, 18);
        assert!(near(got, want, 2), "at {t}: {got:?}, want {want:?}");
    }
    assert!(r.warnings.is_empty(), "{:?}", r.warnings);
}

#[test]
fn whip_mirrors_at_the_edges_instead_of_wrapping() {
    let _gpu = gpu_lock();
    let dir = tempfile::tempdir().unwrap();
    let Some(mut r) = renderer(dir.path()) else {
        return;
    };
    add_effect(&mut r, "halves", HALVES);
    // The shader file in the repo, not the copy embedded at build time (a
    // target dir shared by several checkouts can hold another one's copy).
    let whip = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../plugins/whip");
    let whip = fw_plugins::Plugin::load_dir(&whip).unwrap();
    r.registry.plugins.insert("whip".into(), whip);
    let p = project(
        r##"{"settings":{"width":320,"height":180,"fps":30},"tracks":[
          {"id":"v1","kind":"video","clips":[
            {"id":"a","start":0,"duration":2,"color":"#00ff00"},
            {"id":"b","start":2,"duration":2,"color":"#ffffff","effects":[{"plugin":"halves"}],
             "transition":{"plugin":"whip","duration":1,"params":{"blur":0.5}}}]}]}"##,
    );
    // 70% through, the red/blue clip swings in from the right with a wide
    // smear. Wrapped samples would bring its blue half round to the left
    // edge and its red half to the right edge.
    let (w, _, d) = r.frame_rgba(&p, 2.2).unwrap();
    let edges = [px(&d, w, 0, 90), px(&d, w, w - 1, 90)];
    assert_eq!(edges.map(hue), ['r', 'b'], "{edges:?}");
    assert!(r.warnings.is_empty(), "{:?}", r.warnings);
}
