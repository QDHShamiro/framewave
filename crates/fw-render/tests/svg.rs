//! SVG stills on a real GPU: they are drawn at the size they show, so edges
//! stay crisp both when a sticker is tiny and when it is scaled far up.
//! A picture decoded at its fitted size would fail both checks: scaled up 3x
//! its edges go soft, and shrunk to 8 % its thin lines flicker between fully
//! lit and missing. Skips itself when there is no GPU adapter; needs no ffmpeg.

use std::path::Path;
use std::sync::{Mutex, MutexGuard};

use fw_core::Project;
use fw_render::{RenderOptions, Renderer};

/// White square over the middle 40 % of the view box.
const SQUARE: &str = r##"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 100 100"><rect x="30" y="30" width="40" height="40" fill="#ffffff"/></svg>"##;

/// One GPU test at a time (software Vulkan can crash on parallel devices).
fn gpu_lock() -> MutexGuard<'static, ()> {
    static GPU: Mutex<()> = Mutex::new(());
    GPU.lock().unwrap_or_else(|e| e.into_inner())
}

fn renderer(base: &Path) -> Option<Renderer> {
    let opts = RenderOptions {
        lookahead: 0.0,
        ..Default::default()
    };
    match Renderer::new(base, opts) {
        Ok(r) => Some(r),
        Err(e) => {
            eprintln!("skipped: no GPU ({e:#})");
            None
        }
    }
}

/// Ten white vertical lines, each 1 % of the view box wide.
fn lines() -> String {
    let bars: String = (0..10)
        .map(|i| {
            format!(
                r##"<rect x="{}" y="0" width="1" height="100" fill="#ffffff"/>"##,
                5 + 10 * i
            )
        })
        .collect();
    format!(r#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 100 100">{bars}</svg>"#)
}

/// 1920x1080 black frame with `src` on top at `scale` (1 = fitted, 1080 px).
fn project(src: &str, scale: f64) -> Project {
    let json = format!(
        r##"{{"settings":{{"width":1920,"height":1080,"fps":30}},"tracks":[
          {{"id":"v1","kind":"video","clips":[{{"start":0,"duration":2,"color":"#000000"}}]}},
          {{"id":"v2","kind":"video","clips":[{{"start":0,"duration":2,"src":"{src}",
             "transform":{{"scale":{scale}}}}}]}}]}}"##
    );
    let mut p = Project::from_json(&json).unwrap();
    p.normalize();
    p
}

/// Red values of the middle row of a frame.
fn middle_row(r: &mut Renderer, src: &str, scale: f64) -> Vec<u8> {
    let (w, h, data) = r.frame_rgba(&project(src, scale), 0.5).unwrap();
    assert!(r.warnings.is_empty(), "{:?}", r.warnings);
    (0..w)
        .map(|x| data[((h / 2 * w + x) * 4) as usize])
        .collect()
}

/// Pixels of a row that are fully white, and the widest run of grey ones
/// (a soft edge).
fn solid_and_edge(row: &[u8]) -> (usize, usize) {
    let solid = row.iter().filter(|v| **v > 239).count();
    let (mut run, mut widest) = (0, 0);
    for v in row {
        run = if (17..=239).contains(v) { run + 1 } else { 0 };
        widest = widest.max(run);
    }
    (solid, widest)
}

/// Separate lit runs in a row, and its brightest pixel.
fn lit_runs_and_peak(row: &[u8]) -> (usize, u8) {
    let lit: Vec<bool> = row.iter().map(|v| *v > 16).collect();
    let starts = lit.windows(2).filter(|w| !w[0] && w[1]).count();
    (
        starts + usize::from(lit[0]),
        row.iter().copied().max().unwrap_or(0),
    )
}

#[test]
fn svg_stickers_stay_crisp_small_and_scaled_up() {
    let _gpu = gpu_lock();
    let dir = tempfile::tempdir().unwrap();
    std::fs::write(dir.path().join("sq.svg"), SQUARE).unwrap();
    std::fs::write(dir.path().join("lines.svg"), lines()).unwrap();
    let Some(mut r) = renderer(dir.path()) else {
        return;
    };
    // The square is 40 % of the fitted 1080 px box. Scaled up 3x, a picture
    // decoded at its 2048 px size has 3 soft pixels; drawn at 3240 px, none.
    for (scale, side, soft) in [(0.08, 34.56, 2), (3.0, 1296.0, 1)] {
        let (solid, edge) = solid_and_edge(&middle_row(&mut r, "sq.svg", scale));
        assert!(
            (solid as f64 - side).abs() <= 2.0,
            "scale {scale}: {solid} white pixels across, want {side}"
        );
        assert!(edge <= soft, "scale {scale}: edge {edge} pixels soft");
    }
    // At 8 % each line is 0.86 px wide: drawn at that size, all ten show as
    // partly lit pixels (about 240 once blended). Shrunk from 1080 px, they
    // would be missed or fully lit (255).
    let (runs, peak) = lit_runs_and_peak(&middle_row(&mut r, "lines.svg", 0.08));
    assert_eq!(runs, 10, "every thin line shows");
    assert!(peak < 250, "thin lines are partly lit, brightest {peak}");
}
