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

/// How many pixels pass `f`, and their mean x and y.
fn find(data: &[u8], w: u32, f: impl Fn(&[u8; 4]) -> bool) -> (usize, f64, f64) {
    let (mut n, mut sx, mut sy) = (0, 0.0, 0.0);
    for (i, p) in data.as_chunks::<4>().0.iter().enumerate() {
        if f(p) {
            n += 1;
            sx += (i as u32 % w) as f64;
            sy += (i as u32 / w) as f64;
        }
    }
    let k = n.max(1) as f64;
    (n, sx / k, sy / k)
}

/// A text clip with extra style fields `look` over a black clip.
fn text_on_black(look: &str) -> Project {
    project(&format!(
        r##"{{"settings":{{"width":320,"height":180,"fps":30}},"tracks":[
          {{"id":"v1","kind":"video","clips":[{{"start":0,"duration":2,"color":"#000000"}}]}},
          {{"id":"v2","kind":"video","clips":[{{"start":0,"duration":2,
             "text":{{"content":"HI THERE","size":60,{look}}}}}]}}]}}"##
    ))
}

#[test]
fn text_fill_shadow_and_glow_draw() {
    let _gpu = gpu_lock();
    let dir = tempfile::tempdir().unwrap();
    let Some(mut r) = renderer(dir.path()) else {
        return;
    };
    // Red to blue from left to right over a hard green shadow.
    let p = text_on_black(
        r##""fill":"linear(#ff0000,#0000ff)","shadow":{"color":"#00ff00","x":8,"y":8,"blur":0}"##,
    );
    let (w, _, data) = r.frame_rgba(&p, 0.5).unwrap();
    let red = find(&data, w, |p| p[0] > 150 && p[1] < 60 && p[2] < 100);
    let blue = find(&data, w, |p| p[2] > 150 && p[1] < 60 && p[0] < 100);
    assert!(red.0 > 100 && blue.0 > 100, "red {red:?} blue {blue:?}");
    assert!(red.1 + 40.0 < blue.1, "red left of blue: {red:?} {blue:?}");
    let letters = find(&data, w, |p| p[0] as u32 + p[2] as u32 > 200 && p[1] < 60);
    let green = find(&data, w, |p| p[1] > 150 && p[0] < 60 && p[2] < 60);
    assert!(green.0 > 100, "no shadow: {green:?}");
    assert!(
        green.1 > letters.1 + 3.0 && green.2 > letters.2 + 3.0,
        "shadow below and right: {green:?} letters {letters:?}"
    );
    // A magenta glow lights up the black around white letters.
    let p = text_on_black(r##""glow":{"color":"#ff00ff","radius":24,"strength":2}"##);
    let (w, _, data) = r.frame_rgba(&p, 0.5).unwrap();
    let white = find(&data, w, |p| p[0] > 200 && p[1] > 200 && p[2] > 200);
    let glow = find(&data, w, |p| p[0] > 40 && p[2] > 40 && p[1] < 30);
    assert!(white.0 > 300, "letters {white:?}");
    assert!(glow.0 > white.0, "glow {glow:?} letters {white:?}");
    assert!(r.warnings.is_empty(), "{:?}", r.warnings);
}

#[test]
fn new_letter_motions_draw() {
    let _gpu = gpu_lock();
    let dir = tempfile::tempdir().unwrap();
    let Some(mut r) = renderer(dir.path()) else {
        return;
    };
    let white = |data: &[u8]| find(data, 320, |p| p[0] > 200 && p[1] > 200 && p[2] > 200).0;
    for motion in ["blur_in", "reveal", "wave", "glitch", "bounce"] {
        let p = project(&format!(
            r##"{{"settings":{{"width":320,"height":180,"fps":30}},"tracks":[
              {{"id":"v1","kind":"video","clips":[{{"start":0,"duration":2,
                 "text":{{"content":"MOVE","size":60,"anim":{{"style":"{motion}","per":0.1}}}}}}]}}]}}"##
        ));
        let (_, _, early) = r.frame_rgba(&p, 0.1).unwrap();
        let (_, _, later) = r.frame_rgba(&p, 0.2).unwrap();
        let (_, _, end) = r.frame_rgba(&p, 1.9).unwrap();
        assert!(white(&end) > 300, "{motion}: text missing at the end");
        assert!(early != later && early != end, "{motion} does not move");
    }
    assert!(r.warnings.is_empty(), "{:?}", r.warnings);
}
