//! SVG stills. resvg draws them at exactly the size the renderer shows, so
//! icons and stickers stay sharp at any scale. Only self-contained files
//! work: links to other files or images are refused, and no fonts are
//! loaded, so text has to be converted to paths first.

use std::path::Path;
use std::sync::Mutex;

use anyhow::{Context, Result, anyhow, bail};
use resvg::{tiny_skia, usvg};

use crate::decode::{Frame, PixelFormat};
use crate::probe::MediaInfo;

/// Biggest SVG file Framewave reads.
pub const MAX_BYTES: u64 = 4 * 1024 * 1024;

/// Long side `probe` reports. Only the aspect really matters: the renderer
/// asks `decode_image` for the size the SVG covers on screen.
pub const NOMINAL_SIDE: u32 = 2048;

/// Biggest side an SVG is drawn at.
pub const MAX_SIDE: u32 = 4096;

/// True for `.svg` files.
pub fn is_svg_path(p: &Path) -> bool {
    p.extension()
        .and_then(|e| e.to_str())
        .is_some_and(|e| e.eq_ignore_ascii_case("svg"))
}

/// Parses SVG data; `name` is used in errors. Refuses files over 4 MB,
/// SVGZ, text and anything linked through `<image>` or `<feImage>`.
pub fn parse(data: &[u8], name: &str) -> Result<usvg::Tree> {
    if data.len() as u64 > MAX_BYTES {
        bail!(
            "{name} is {:.1} MB; SVG files may be at most 4 MB",
            data.len() as f64 / 1_048_576.0
        );
    }
    if data.starts_with(&[0x1f, 0x8b]) {
        bail!("{name} is a compressed SVGZ; unzip it to a plain .svg first");
    }
    let linked = Mutex::new(None::<String>);
    let note = |what: String| {
        linked
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .get_or_insert(what);
    };
    let resolvers = usvg::Resolvers {
        image_href: usvg::ImageHrefResolver {
            resolve_data: Box::new(|mime, _, _, _| {
                note(format!("an embedded {mime} image"));
                None
            }),
            resolve_string: Box::new(|href, _, _| {
                note(href.to_string());
                None
            }),
        },
    };
    let tree = usvg::Tree::from_data(data, &usvg::Options::default(), &resolvers)
        .map_err(|e| anyhow!("{name} is not a valid SVG: {e}"))?;
    if let Some(what) = linked.lock().unwrap_or_else(|e| e.into_inner()).take() {
        bail!(
            "{name} links {what}; Framewave only draws self-contained SVGs without <image> or <feImage>, so put the shapes into the file or use a PNG instead"
        );
    }
    if data.windows(5).any(|w| w == b"<text") {
        bail!(
            "{name} contains <text>, which Framewave does not draw (it loads no fonts); convert the text to paths (Inkscape: Path > Object to Path) or add it with the text tool"
        );
    }
    Ok(tree)
}

/// Reads and parses an SVG file.
pub fn load(path: &Path) -> Result<usvg::Tree> {
    let len = std::fs::metadata(path)
        .with_context(|| format!("media file not found: {}", path.display()))?
        .len();
    let name = path.display().to_string();
    if len > MAX_BYTES {
        bail!(
            "{name} is {:.1} MB; SVG files may be at most 4 MB",
            len as f64 / 1_048_576.0
        );
    }
    let data = std::fs::read(path).with_context(|| format!("cannot read {name}"))?;
    parse(&data, &name)
}

/// Stream info of an SVG: a still whose long side is `NOMINAL_SIDE`, with
/// the aspect of the SVG.
pub fn probe(path: &Path, size_bytes: u64) -> Result<MediaInfo> {
    let (width, height) = nominal_size(&load(path)?);
    Ok(MediaInfo {
        path: path.display().to_string(),
        duration: 0.0,
        has_video: true,
        has_audio: false,
        still: true,
        width,
        height,
        fps: 0.0,
        fps_exact: String::new(),
        video_codec: Some("svg".into()),
        audio_codec: None,
        sample_rate: 0,
        channels: 0,
        pix_fmt: None,
        bit_rate: 0,
        size_bytes,
    })
}

/// Size with the long side `NOMINAL_SIDE` and the aspect of the SVG.
pub fn nominal_size(tree: &usvg::Tree) -> (u32, u32) {
    let s = tree.size();
    let k = NOMINAL_SIDE as f32 / s.width().max(s.height());
    (
        ((s.width() * k).round() as u32).max(1),
        ((s.height() * k).round() as u32).max(1),
    )
}

/// Pixel size to draw an SVG clip at: `base` (its fitted size on the
/// canvas) times the clip's largest scale, so it stays sharp when it grows
/// and costs little when it is small. Sides are even, at most `MAX_SIDE`.
pub fn draw_size(base: (f64, f64), scale: &fw_core::Anim) -> (u32, u32) {
    let grow = match scale {
        fw_core::Anim::Const(v) => v.abs(),
        fw_core::Anim::Keys(keys) => keys.iter().map(|k| k.v.abs()).fold(0.0, f64::max),
    };
    let (w, h) = (base.0 * grow, base.1 * grow);
    let fit = (MAX_SIDE as f64 / w.max(h)).min(1.0);
    let even = |v: f64| ((v * fit).round() as u32).max(2).next_multiple_of(2);
    (even(w), even(h))
}

/// Draws an SVG file at exactly `w`x`h` as straight-alpha RGBA on a
/// transparent background, like `decode_image` gives for pictures.
pub fn decode(path: &Path, w: u32, h: u32, t: f64) -> Result<Frame> {
    let data =
        rasterize(&load(path)?, w, h).with_context(|| format!("cannot draw {}", path.display()))?;
    Ok(Frame {
        width: w,
        height: h,
        format: PixelFormat::Rgba,
        data,
        t,
    })
}

/// Draws a parsed SVG at exactly `w`x`h` (its viewport stretched to fill)
/// as straight-alpha RGBA.
pub fn rasterize(tree: &usvg::Tree, w: u32, h: u32) -> Result<Vec<u8>> {
    if w == 0 || h == 0 || w > MAX_SIDE || h > MAX_SIDE {
        bail!("size {w}x{h} is not allowed; each side must be 1 to {MAX_SIDE} pixels");
    }
    let mut pm = tiny_skia::Pixmap::new(w, h).context("out of memory for the SVG picture")?;
    let s = tree.size();
    let fit = tiny_skia::Transform::from_scale(w as f32 / s.width(), h as f32 / s.height());
    resvg::render(tree, fit, &mut pm.as_mut());
    Ok(pm.take_demultiplied())
}

#[cfg(test)]
mod tests {
    use super::*;

    const RECT: &str = r##"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 100 50"><rect x="25" y="10" width="50" height="30" fill="#ff0000" fill-opacity="0.5"/></svg>"##;

    fn file(dir: &Path, name: &str, text: &str) -> std::path::PathBuf {
        let p = dir.join(name);
        std::fs::write(&p, text).unwrap();
        p
    }

    fn px(data: &[u8], w: u32, x: u32, y: u32) -> [u8; 4] {
        let i = ((y * w + x) * 4) as usize;
        [data[i], data[i + 1], data[i + 2], data[i + 3]]
    }

    #[test]
    fn probe_reports_a_still_with_the_svg_aspect() {
        let dir = tempfile::tempdir().unwrap();
        let p = file(dir.path(), "wide.svg", RECT);
        let info = crate::probe(&p).unwrap();
        assert!(info.still && info.has_video && !info.has_audio);
        assert_eq!((info.width, info.height), (2048, 1024));
        assert_eq!(info.duration, 0.0);
        let tall = file(
            dir.path(),
            "tall.svg",
            r#"<svg xmlns="http://www.w3.org/2000/svg" width="30" height="120"/>"#,
        );
        let info = crate::probe(&tall).unwrap();
        assert_eq!((info.width, info.height), (512, 2048));
    }

    #[test]
    fn decode_draws_at_the_asked_size_with_straight_alpha() {
        let dir = tempfile::tempdir().unwrap();
        let p = file(dir.path(), "rect.svg", RECT);
        for (w, h) in [(200, 100), (36, 18)] {
            let f = crate::decode_image(&p, w, h, 0.0).unwrap();
            assert_eq!(
                (f.width, f.height, f.data.len()),
                (w, h, (w * h * 4) as usize)
            );
            for (x, y) in [(0, 0), (w - 1, 0), (0, h - 1), (w - 1, h - 1)] {
                assert_eq!(px(&f.data, w, x, y)[3], 0, "corner {x},{y} at {w}x{h}");
            }
            let c = px(&f.data, w, w / 2, h / 2);
            // Straight alpha: full red at half coverage, not a dark 128.
            assert!(c[0] >= 250 && c[1] == 0 && c[2] == 0, "{c:?}");
            assert!((120..=135).contains(&c[3]), "{c:?}");
        }
    }

    #[test]
    fn draw_size_follows_the_largest_scale_up_to_the_cap() {
        use fw_core::{Anim, Ease, Key};
        let key = |t, v| Key {
            t,
            v,
            ease: Ease::Linear,
        };
        assert_eq!(draw_size((720.0, 720.0), &Anim::Const(0.08)), (58, 58));
        assert_eq!(draw_size((720.0, 360.0), &Anim::Const(-1.0)), (720, 360));
        let pop = Anim::Keys(vec![key(0.0, 0.0), key(0.13, 0.27), key(0.3, 0.25)]);
        assert_eq!(draw_size((720.0, 720.0), &pop), (194, 194));
        assert_eq!(draw_size((1280.0, 720.0), &Anim::Const(3.0)), (3840, 2160));
        assert_eq!(draw_size((1920.0, 1080.0), &Anim::Const(3.0)), (4096, 2304));
        assert_eq!(draw_size((100.0, 100.0), &Anim::Const(0.0)), (2, 2));
    }

    #[test]
    fn linked_images_and_text_are_refused() {
        let external = r#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 10 10"><image href="photo.png" width="10" height="10"/></svg>"#;
        let e = parse(external.as_bytes(), "a.svg").unwrap_err().to_string();
        assert!(e.contains("a.svg links photo.png"), "{e}");
        let web = r#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 10 10"><filter id="f"><feImage href="https://example.com/x.svg"/></filter><rect width="10" height="10" filter="url(#f)"/></svg>"#;
        let e = parse(web.as_bytes(), "b.svg").unwrap_err().to_string();
        assert!(e.contains("links https://example.com/x.svg"), "{e}");
        let nested = r#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 10 10"><image href="data:image/svg+xml;utf8,&lt;svg xmlns='http://www.w3.org/2000/svg'/&gt;" width="10" height="10"/></svg>"#;
        let e = parse(nested.as_bytes(), "c.svg").unwrap_err().to_string();
        assert!(e.contains("embedded image/svg+xml image"), "{e}");
        let text =
            r#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 10 10"><text>hi</text></svg>"#;
        let e = parse(text.as_bytes(), "d.svg").unwrap_err().to_string();
        assert!(e.contains("d.svg contains <text>"), "{e}");
    }

    #[test]
    fn big_and_broken_files_are_refused_with_the_reason() {
        let dir = tempfile::tempdir().unwrap();
        let mut big =
            String::from(r#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 10 10">"#);
        while big.len() as u64 <= MAX_BYTES {
            big.push_str("<!-- padding padding padding padding padding padding -->\n");
        }
        big.push_str("</svg>");
        let p = file(dir.path(), "big.svg", &big);
        let e = crate::probe(&p).unwrap_err().to_string();
        assert!(
            e.contains("big.svg is 4.0 MB") && e.contains("at most 4 MB"),
            "{e}"
        );
        let p = file(dir.path(), "broken.svg", "<svg><g></svg>");
        let e = format!("{:#}", crate::decode_image(&p, 10, 10, 0.0).unwrap_err());
        assert!(e.contains("broken.svg is not a valid SVG"), "{e}");
    }
}
