//! GPU tests for the plugins `enhance` adds: levels, sharpen and deband.
//! They skip themselves when there is no GPU adapter.

use std::path::Path;
use std::sync::{Mutex, MutexGuard};

use fw_core::Project;
use fw_render::{RenderOptions, Renderer};

/// One GPU test at a time (software Vulkan can crash with parallel devices).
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

fn project(json: &str) -> Project {
    let mut p = Project::from_json(json).unwrap();
    p.normalize();
    p
}

/// A project of `w`x`h` with one track per clip, bottom to top.
fn layers(w: u32, h: u32, clips: &[String]) -> Project {
    let tracks: Vec<String> = clips
        .iter()
        .enumerate()
        .map(|(i, c)| format!(r#"{{"id":"v{i}","kind":"video","clips":[{c}]}}"#))
        .collect();
    project(&format!(
        r#"{{"settings":{{"width":{w},"height":{h},"fps":30}},"tracks":[{}]}}"#,
        tracks.join(",")
    ))
}

fn color(hex: &str, crop: [f64; 4], fx: &str) -> String {
    format!(
        r#"{{"start":0,"duration":1,"color":"{hex}","transform":{{"crop":{crop:?}}},"effects":[{fx}]}}"#
    )
}

fn adjust(fx: &str) -> String {
    format!(r#"{{"start":0,"duration":1,"adjust":true,"effects":[{fx}]}}"#)
}

/// Red channel of row `y`, one value per column.
fn row(data: &[u8], w: u32, y: u32) -> Vec<f64> {
    (0..w)
        .map(|x| data[((y * w + x) * 4) as usize] as f64)
        .collect()
}

fn srgb_to_linear(c: f64) -> f64 {
    if c <= 0.04045 {
        c / 12.92
    } else {
        ((c + 0.055) / 1.055).powf(2.4)
    }
}

fn linear_to_srgb(c: f64) -> f64 {
    if c <= 0.0031308 {
        c * 12.92
    } else {
        1.055 * c.powf(1.0 / 2.4) - 0.055
    }
}

/// What levels should give, in f64: [black, white, gamma, r, g, b, saturation].
fn levels_model(rgb: [u8; 3], p: [f64; 7]) -> [f64; 3] {
    let [black, white, gamma, r, g, b, sat] = p;
    let gains = [r, g, b];
    let c: Vec<f64> = (0..3)
        .map(|i| {
            let lin = (srgb_to_linear(rgb[i] as f64 / 255.0) * gains[i]).clamp(0.0, 1.0);
            let v = ((linear_to_srgb(lin) - black) / (white - black)).clamp(0.0, 1.0);
            v.powf(1.0 / gamma)
        })
        .collect();
    let luma = 0.2126 * c[0] + 0.7152 * c[1] + 0.0722 * c[2];
    [0, 1, 2].map(|i| ((luma + (c[i] - luma) * sat).clamp(0.0, 1.0)) * 255.0)
}

#[test]
fn levels_maps_points_and_gains() {
    let _gpu = gpu_lock();
    let dir = tempfile::tempdir().unwrap();
    let Some(mut r) = renderer(dir.path()) else {
        return;
    };
    // The first two cases put the black and white points on 0 and 255.
    let cases: [([u8; 3], [f64; 7]); 6] = [
        ([26, 26, 26], [0.1, 0.9, 1.0, 1.0, 1.0, 1.0, 1.0]),
        ([230, 230, 230], [0.1, 0.9, 1.0, 1.0, 1.0, 1.0, 1.0]),
        ([128, 128, 128], [0.1, 0.9, 1.0, 1.0, 1.0, 1.0, 1.0]),
        ([128, 128, 128], [0.0, 1.0, 1.0, 1.1, 1.0, 0.9, 1.0]),
        ([64, 64, 64], [0.0, 1.0, 2.0, 1.0, 1.0, 1.0, 1.0]),
        ([128, 64, 192], [0.05, 0.95, 1.2, 1.05, 1.0, 0.95, 0.0]),
    ];
    for (rgb, p) in cases {
        let fx = format!(
            r#"{{"plugin":"levels","params":{{"black":{},"white":{},"gamma":{},"red":{},"green":{},"blue":{},"saturation":{}}}}}"#,
            p[0], p[1], p[2], p[3], p[4], p[5], p[6]
        );
        let hex = format!("#{:02x}{:02x}{:02x}", rgb[0], rgb[1], rgb[2]);
        let (_, _, d) = r
            .frame_rgba(&layers(16, 16, &[color(&hex, [0.0; 4], &fx)]), 0.5)
            .unwrap();
        let want = levels_model(rgb, p);
        let got = [d[0], d[1], d[2]];
        for i in 0..3 {
            assert!(
                (got[i] as f64 - want[i]).abs() <= 1.5,
                "{hex} with {p:?}: got {got:?}, want {want:?}"
            );
        }
    }
    assert!(r.warnings.is_empty(), "{:?}", r.warnings);
}

/// Sum of squared steps: higher when the same rise happens over fewer pixels.
fn acutance(v: &[f64]) -> f64 {
    v.windows(2).map(|p| (p[1] - p[0]).powi(2)).sum()
}

#[test]
fn sharpen_raises_edge_contrast_within_the_halo_limit() {
    let _gpu = gpu_lock();
    let dir = tempfile::tempdir().unwrap();
    let Some(mut r) = renderer(dir.path()) else {
        return;
    };
    let edge = |fx: &str| {
        layers(
            128,
            32,
            &[
                color("#404040", [0.0; 4], ""),
                color("#c0c0c0", [0.5, 0.0, 0.0, 0.0], ""),
                adjust(fx),
            ],
        )
    };
    let blur = r#"{"plugin":"blur","params":{"radius":2}}"#;
    let sharp = r#"{"plugin":"sharpen","params":{"amount":1,"halo":0.02}}"#;
    let (w, _, soft) = r.frame_rgba(&edge(blur), 0.5).unwrap();
    let (_, _, crisp) = r
        .frame_rgba(&edge(&format!("{blur},{sharp}")), 0.5)
        .unwrap();
    let (soft, crisp) = (row(&soft, w, 16), row(&crisp, w, 16));
    let (a, b) = (acutance(&soft), acutance(&crisp));
    assert!(b > a * 1.1, "edge contrast {a} -> {b}\n{soft:?}\n{crisp:?}");
    // Overshoot happens but stays within halo (0.02 = 5.1 codes) + rounding.
    let (lo, hi) = crisp
        .iter()
        .fold((255.0f64, 0.0f64), |(l, h), &v| (l.min(v), h.max(v)));
    assert!(lo < 63.0, "no overshoot at all: {crisp:?}");
    assert!(lo >= 58.0 && hi <= 198.0, "halo past the limit: {crisp:?}");
    // Flat areas stay as they were.
    assert!((crisp[8] - 64.0).abs() <= 1.0 && (crisp[120] - 192.0).abs() <= 1.0);
    assert!(r.warnings.is_empty(), "{:?}", r.warnings);
}

/// Mean of the red channel per column over rows `y0..y1`.
fn column_means(data: &[u8], w: u32, y0: u32, y1: u32) -> Vec<f64> {
    let rows: Vec<Vec<f64>> = (y0..y1).map(|y| row(data, w, y)).collect();
    (0..w as usize)
        .map(|x| rows.iter().map(|r| r[x]).sum::<f64>() / rows.len() as f64)
        .collect()
}

fn jumps(m: &[f64]) -> usize {
    m.windows(2).filter(|p| (p[1] - p[0]).abs() >= 0.5).count()
}

#[test]
fn deband_smooths_steps_and_keeps_hard_edges() {
    let _gpu = gpu_lock();
    let dir = tempfile::tempdir().unwrap();
    let Some(mut r) = renderer(dir.path()) else {
        return;
    };
    // 16 bands one 8-bit code apart, 16 px each, and a bright square
    // (x 96..128, y 80..128) as the hard edge.
    let scene = |fx: Option<&str>| {
        let mut clips: Vec<String> = (0..16)
            .map(|k| {
                let v = 0x30 + k;
                let crop = [k as f64 / 16.0, 0.0, 1.0 - (k + 1) as f64 / 16.0, 0.0];
                color(&format!("#{v:02x}{v:02x}{v:02x}"), crop, "")
            })
            .collect();
        clips.push(color("#e0e0e0", [0.375, 0.625, 0.5, 0.0], ""));
        clips.extend(fx.map(adjust));
        layers(256, 128, &clips)
    };
    let fx = r#"{"plugin":"deband","params":{"threshold":2,"radius":16,"dither":1}}"#;
    let (w, _, before) = r.frame_rgba(&scene(None), 0.5).unwrap();
    let (_, _, after) = r.frame_rgba(&scene(Some(fx)), 0.5).unwrap();
    // Rows 0..32 are more than 48 px (3 rounds x radius) above the square.
    let (mb, ma) = (
        column_means(&before, w, 0, 32),
        column_means(&after, w, 0, 32),
    );
    let (jb, ja) = (jumps(&mb), jumps(&ma));
    assert!(jb >= 15, "the test scene has steps: {mb:?}");
    assert!(ja <= jb / 3, "steps {jb} -> {ja}: {ma:?}");
    // The gradient itself stays.
    assert!((ma[24] - mb[24]).abs() <= 1.0 && (ma[232] - mb[232]).abs() <= 1.0);
    // The square and the band next to it keep their values at the edge.
    let at = |d: &[u8], x: u32, y: u32| d[((y * w + x) * 4) as usize] as i32;
    for y in [84, 100, 120] {
        assert!(
            (at(&after, 96, y) - 0xe0).abs() <= 1,
            "square edge at y {y}"
        );
        assert!((at(&after, 110, y) - 0xe0).abs() <= 1, "square at y {y}");
        assert!(
            (at(&after, 95, y) - 0x35).abs() <= 2,
            "band next to the edge at y {y}"
        );
    }
    assert!(r.warnings.is_empty(), "{:?}", r.warnings);
}
