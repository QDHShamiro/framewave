use super::*;
use fw_core::{TextAnim, TextGlow, TextMotion, TextShadow};

fn font(name: &str) -> Arc<fontdue::Font> {
    Fonts::default().get(name, Path::new(".")).0
}

/// Still text in Anton at scale 1.
fn draw(s: &TextStyle) -> TextImage {
    rasterize(s, &font("Anton"), 1.0, 1000.0, 0.0, &[])
}

/// Animated text in Anton, `t` seconds into a 2 s clip.
fn draw_at(s: &TextStyle, t: f64) -> TextImage {
    rasterize(s, &font("Anton"), 1.0, 1000.0, 0.0, &glyph_looks(s, t, 2.0))
}

fn animated(text: &str, style: TextMotion, per: f64) -> TextStyle {
    TextStyle {
        anim: Some(TextAnim {
            style,
            per,
            times: vec![],
            highlight: None,
        }),
        ..TextStyle::new(text)
    }
}

fn opaque(img: &TextImage) -> usize {
    img.rgba.chunks(4).filter(|p| p[3] > 128).count()
}

/// `n` pixels of row `y` from column `x`.
fn span(img: &TextImage, x: usize, y: usize, n: usize) -> &[u8] {
    let i = (y * img.width as usize + x) * 4;
    &img.rgba[i..i + n * 4]
}

fn pixel(img: &TextImage, x: usize, y: usize) -> &[u8] {
    span(img, x, y, 1)
}

/// True when nothing touches the outermost pixels of the image.
fn clear_border(img: &TextImage) -> bool {
    let (w, h) = (img.width as usize, img.height as usize);
    (0..w).all(|x| pixel(img, x, 0)[3] == 0 && pixel(img, x, h - 1)[3] == 0)
        && (0..h).all(|y| pixel(img, 0, y)[3] == 0 && pixel(img, w - 1, y)[3] == 0)
}

/// Lowest row with anything in it.
fn lowest(img: &TextImage) -> Option<usize> {
    (0..img.height as usize).rev().find(|&y| {
        span(img, 0, y, img.width as usize)
            .chunks(4)
            .any(|p| p[3] > 0)
    })
}

/// FNV-1a of the size and the pixels.
fn checksum(img: &TextImage) -> u64 {
    img.width
        .to_le_bytes()
        .into_iter()
        .chain(img.height.to_le_bytes())
        .chain(img.rgba.iter().copied())
        .fold(0xcbf2_9ce4_8422_2325, |h, b| {
            (h ^ b as u64).wrapping_mul(0x0100_0000_01b3)
        })
}

#[test]
fn outline_grows_text() {
    let mut fonts = Fonts::default();
    let (font, found) = fonts.get("Anton", Path::new("."));
    assert!(found);
    let mut s = TextStyle::new("Hello world");
    let plain = rasterize(&s, &font, 1.0, 1000.0, 0.0, &[]);
    s.outline = Some("#000000".into());
    s.outline_width = 8.0;
    let out = rasterize(&s, &font, 1.0, 1000.0, 0.0, &[]);
    assert!(out.width >= plain.width + 16);
    assert!(opaque(&out) > opaque(&plain));
}

#[test]
fn typewriter_and_karaoke_change_the_image() {
    let mut fonts = Fonts::default();
    let (font, _) = fonts.get("Anton", Path::new("."));
    let mut s = TextStyle::new("ONE TWO");
    s.outline = Some("#000000".into());
    s.outline_width = 6.0;
    let yellow = |img: &TextImage| {
        img.rgba
            .chunks(4)
            .filter(|p| p[3] > 200 && p[0] > 200 && p[1] > 150 && p[2] < 80)
            .count()
    };
    let full = rasterize(&s, &font, 1.0, 1000.0, 0.0, &[]);
    s.anim = Some(TextAnim {
        style: TextMotion::Typewriter,
        per: 0.1,
        times: vec![],
        highlight: Some("#ffd400".into()),
    });
    let half = rasterize(&s, &font, 1.0, 1000.0, 0.0, &glyph_looks(&s, 0.25, 1.0));
    assert_eq!(glyph_looks(&s, 0.25, 1.0).len(), 6);
    assert!(
        opaque(&half) * 3 < opaque(&full) * 2,
        "typewriter hides letters"
    );
    assert!(opaque(&half) > 0);
    s.anim.as_mut().unwrap().style = TextMotion::Karaoke;
    let k = rasterize(&s, &font, 1.0, 1000.0, 0.0, &glyph_looks(&s, 0.1, 1.0));
    assert!(yellow(&k) > 50, "spoken word is yellow");
    assert_eq!(yellow(&full), 0);
}

#[test]
fn wraps_long_text() {
    let mut fonts = Fonts::default();
    let (font, _) = fonts.get("Poppins", Path::new("."));
    let s = TextStyle {
        size: 60.0,
        ..TextStyle::new("one two three four five six seven")
    };
    let img = rasterize(&s, &font, 1.0, 300.0, 0.0, &[]);
    assert!(img.width <= 300 + 10);
    assert!(img.height > 60 * 2);
}

/// Still text as drawn before fills, shadows and glows: plain, outlined,
/// boxed at half scale with extra room, wrapped and left aligned.
fn still_cases() -> Vec<TextImage> {
    let (anton, poppins) = (font("Anton"), font("Poppins"));
    let hello = TextStyle::new("Hello world");
    let outlined = TextStyle {
        outline: Some("#000000".into()),
        outline_width: 8.0,
        ..hello.clone()
    };
    let boxed = TextStyle {
        background: Some("#000000aa".into()),
        outline: Some("#1a1a1a".into()),
        outline_width: 5.0,
        uppercase: true,
        ..TextStyle::new("Wait for it")
    };
    let wrapped = TextStyle {
        size: 60.0,
        align: Align::Left,
        color: "#ff8800cc".into(),
        outline: Some("#0000ff80".into()),
        outline_width: 3.0,
        ..TextStyle::new("one two three four five six seven")
    };
    vec![
        rasterize(&hello, &anton, 1.0, 1000.0, 0.0, &[]),
        rasterize(&outlined, &anton, 1.0, 1000.0, 0.0, &[]),
        rasterize(&boxed, &anton, 0.5, 1000.0, 20.0, &[]),
        rasterize(&wrapped, &poppins, 1.0, 300.0, 0.0, &[]),
    ]
}

/// The older motions mid-way: typewriter and karaoke with a highlight, pop
/// and rise over two right aligned lines.
fn moving_cases() -> Vec<TextImage> {
    let mut typed = TextStyle {
        outline: Some("#000000".into()),
        outline_width: 6.0,
        ..animated("ONE TWO", TextMotion::Typewriter, 0.1)
    };
    typed.anim.as_mut().unwrap().highlight = Some("#ffd400".into());
    let mut sung = typed.clone();
    sung.anim.as_mut().unwrap().style = TextMotion::Karaoke;
    let popped = TextStyle {
        align: Align::Right,
        ..animated("Big\nnews today", TextMotion::Pop, 0.2)
    };
    let mut risen = popped.clone();
    risen.anim.as_mut().unwrap().style = TextMotion::Rise;
    let anton = font("Anton");
    let at = |s: &TextStyle, t: f64, len: f64| {
        rasterize(s, &anton, 1.0, 1000.0, 0.0, &glyph_looks(s, t, len))
    };
    vec![
        at(&typed, 0.25, 1.0),
        at(&sung, 0.1, 1.0),
        at(&popped, 0.25, 2.0),
        at(&risen, 0.3, 2.0),
    ]
}

#[test]
fn plain_text_raster_is_unchanged() {
    // Size and checksum of each case from before gradient fills, shadows,
    // glows and the new motions: text without them must not move a pixel.
    let want = [
        (436, 149, 0xb245_34b0_7e23_cb63),
        (452, 165, 0xe234_e4a7_52a8_1f07),
        (282, 149, 0x794e_6542_61a1_7910),
        (295, 370, 0x0af9_2812_0c30_fa36),
        (404, 239, 0x2330_d388_43ae_2487),
        (404, 239, 0x7f30_c192_9fe5_b89e),
        (528, 372, 0x4b29_9460_e6ec_50ec),
        (528, 372, 0x5724_74c0_1cb3_c1b0),
    ];
    let got = still_cases().into_iter().chain(moving_cases());
    for (i, (img, want)) in got.zip(want).enumerate() {
        assert_eq!((img.width, img.height, checksum(&img)), want, "case {i}");
    }
}

#[test]
fn effects_pad_evenly_so_text_stays_centred() {
    let plain_style = TextStyle {
        outline: Some("#000000".into()),
        outline_width: 4.0,
        ..TextStyle::new("Centre me")
    };
    let plain = draw(&plain_style);
    // An invisible shadow only adds room, the same on every side.
    let padded = draw(&TextStyle {
        shadow: Some(TextShadow {
            color: "#00000000".into(),
            x: 9.0,
            y: -5.0,
            blur: 10.0,
        }),
        ..plain_style
    });
    let (dw, dh) = (padded.width - plain.width, padded.height - plain.height);
    assert!(dw > 0 && dw == dh && dw % 2 == 0, "{dw} x {dh}");
    let d = dw as usize / 2;
    let n = plain.width as usize;
    for y in 0..plain.height as usize {
        assert_eq!(span(&padded, d, y + d, n), span(&plain, 0, y, n), "row {y}");
    }
}

#[test]
fn shadow_falls_at_its_offset() {
    let shadow = |blur| TextStyle {
        shadow: Some(TextShadow {
            color: "#ff0000".into(),
            x: 12.0,
            y: 16.0,
            blur,
        }),
        ..TextStyle::new("Hi")
    };
    let img = draw(&shadow(0.0));
    let mut red = 0;
    for y in 0..img.height as usize {
        for x in 0..img.width as usize {
            let p = pixel(&img, x, y);
            if p[3] > 200 && p[0] > 200 && p[1] < 40 {
                red += 1;
                // The letter that casts it sits 12 left and 16 up.
                assert!(pixel(&img, x - 12, y - 16)[3] > 150, "({x}, {y})");
            }
        }
    }
    assert!(red > 300, "{red} shadow pixels");
    // A blurred shadow has soft edges.
    let partly = |img: &TextImage| {
        img.rgba
            .chunks(4)
            .filter(|p| p[3] > 0 && p[3] < 200)
            .count()
    };
    assert!(partly(&draw(&shadow(16.0))) > partly(&img) * 2);
}

#[test]
fn glow_widens_coverage_under_the_letters() {
    let plain = draw(&TextStyle::new("Hi"));
    let glow = |strength| TextStyle {
        glow: Some(TextGlow {
            color: "#00ff00".into(),
            radius: 24.0,
            strength,
        }),
        ..TextStyle::new("Hi")
    };
    let lit = draw(&glow(1.0));
    let seen = |img: &TextImage| img.rgba.chunks(4).filter(|p| p[3] > 8).count();
    assert!(
        seen(&lit) > seen(&plain) * 3 / 2,
        "{} vs {}",
        seen(&lit),
        seen(&plain)
    );
    assert!(lit.rgba.chunks(4).any(|p| p[0] == 0 && p[1] > 8));
    // The letters stay white on top of the green light.
    let d = (lit.width - plain.width) as usize / 2;
    for y in 0..plain.height as usize {
        for x in 0..plain.width as usize {
            if pixel(&plain, x, y)[3] == 255 {
                assert_eq!(pixel(&lit, x + d, y + d), [255u8; 4].as_slice());
            }
        }
    }
    let light = |img: &TextImage| img.rgba.chunks(4).map(|p| p[3] as u64).sum::<u64>();
    assert!(light(&draw(&glow(3.0))) > light(&lit));
}

#[test]
fn gradient_fill_runs_across_the_text() {
    let img = draw(&TextStyle {
        fill: Some("linear(#ff0000,#0000ff)".into()),
        ..TextStyle::new("MMMMMM")
    });
    let (w, h) = (img.width as usize, img.height as usize);
    // Red and blue of the solid letter pixels in some columns.
    let sum = |cols: std::ops::Range<usize>| {
        let (mut r, mut b) = (0u64, 0u64);
        for y in 0..h {
            for x in cols.clone() {
                let p = pixel(&img, x, y);
                if p[3] == 255 {
                    r += p[0] as u64;
                    b += p[2] as u64;
                }
            }
        }
        (r, b)
    };
    let (lr, lb) = sum(0..w / 4);
    let (rr, rb) = sum(3 * w / 4..w);
    assert!(lr > lb * 2, "left is red: {lr} vs {lb}");
    assert!(rb > rr * 2, "right is blue: {rb} vs {rr}");
    // A flat fill wins over `color`; `none` keeps `color`.
    let green = draw(&TextStyle {
        fill: Some("#00ff00".into()),
        ..TextStyle::new("H")
    });
    let solid: Vec<&[u8]> = green.rgba.chunks(4).filter(|p| p[3] == 255).collect();
    assert!(!solid.is_empty() && solid.iter().all(|p| p[..3] == [0, 255, 0]));
    let none = TextStyle {
        fill: Some("none".into()),
        ..TextStyle::new("H")
    };
    assert_eq!(draw(&none).rgba, draw(&TextStyle::new("H")).rgba);
}

#[test]
fn big_shadow_and_glow_are_not_cut_off() {
    let img = draw(&TextStyle {
        shadow: Some(TextShadow {
            color: "#000000".into(),
            x: 30.0,
            y: 40.0,
            blur: 120.0,
        }),
        glow: Some(TextGlow {
            color: "#ff00ff".into(),
            radius: 160.0,
            strength: 4.0,
        }),
        ..TextStyle::new("Wide")
    });
    assert!(clear_border(&img));
    // The light still reaches far out.
    assert!(pixel(&img, 120, img.height as usize / 2)[3] > 0);
}

#[test]
fn letter_motions_stay_inside_a_steady_layer() {
    let motions = [
        TextMotion::BlurIn,
        TextMotion::Reveal,
        TextMotion::Wave,
        TextMotion::Glitch,
        TextMotion::Bounce,
    ];
    for motion in motions {
        let s = TextStyle {
            outline: Some("#000000".into()),
            outline_width: 6.0,
            ..animated("Jump high", motion, 0.08)
        };
        let end = draw_at(&s, 1.9);
        let mut moved = false;
        for i in 0..12 {
            let t = i as f64 * 0.07;
            let img = draw_at(&s, t);
            assert_eq!(img.width, end.width, "{motion:?} at {t}");
            assert_eq!(img.height, end.height, "{motion:?} at {t}");
            assert!(clear_border(&img), "{motion:?} at {t} touches the border");
            moved |= img.rgba != end.rgba;
        }
        assert!(moved, "{motion:?} never moved");
    }
}

#[test]
fn reveal_cuts_letters_off_at_their_line() {
    let s = animated("UP", TextMotion::Reveal, 0.3);
    let looks = glyph_looks(&s, 0.06, 2.0);
    assert!(looks[0].mask && looks[0].dy > 0.3, "{:?}", looks[0]);
    let anton = font("Anton");
    let cut = rasterize(&s, &anton, 1.0, 1000.0, 0.0, &looks);
    let free: Vec<GlyphLook> = looks
        .iter()
        .map(|g| GlyphLook { mask: false, ..*g })
        .collect();
    let whole = rasterize(&s, &anton, 1.0, 1000.0, 0.0, &free);
    assert!(opaque(&cut) > 0, "the top of the word shows");
    assert!(lowest(&cut) < lowest(&whole), "the rest is cut off");
    // The line box ends `pad` rows above the bottom of the image.
    let pad = (96.0f32 * 0.4 + 2.0).ceil() as usize;
    assert!(lowest(&cut).unwrap() < cut.height as usize - pad);
}

#[test]
fn blur_in_softens_and_glitch_splits_the_letters() {
    let s = animated("SOFT", TextMotion::BlurIn, 0.1);
    let partly = |img: &TextImage| {
        img.rgba
            .chunks(4)
            .filter(|p| p[3] > 0 && p[3] < 255)
            .count()
    };
    let early = draw_at(&s, 0.12);
    let done = draw_at(&s, 2.0);
    assert!(
        partly(&early) > partly(&done) * 2,
        "{} vs {}",
        partly(&early),
        partly(&done)
    );
    assert_eq!(done.rgba, draw(&s).rgba, "sharp and still at the end");

    let g = animated("GLITCH", TextMotion::Glitch, 0.05);
    let fringe = |img: &TextImage| {
        img.rgba
            .chunks(4)
            .filter(|p| p[3] > 100 && p[0].abs_diff(p[2]) > 100)
            .count()
    };
    let most = (0..8)
        .map(|i| fringe(&draw_at(&g, 0.03 + i as f64 * 0.04)))
        .max();
    assert!(most > Some(30), "{most:?}");
    let settled = draw_at(&g, 2.0);
    assert_eq!(fringe(&settled), 0);
    assert_eq!(settled.rgba, draw(&g).rgba, "plain at the end");
}

#[test]
fn looks_hash_by_what_shows() {
    let key = |g: GlyphLook| {
        let mut h = std::hash::DefaultHasher::new();
        hash_looks(&[g], 96.0, &mut h);
        h.finish()
    };
    let plain = GlyphLook::PLAIN;
    // A hundredth of a pixel does not show; a pixel of move, blur, split,
    // a cut or a step of alpha does.
    let tiny = GlyphLook {
        dx: 0.0001,
        ..plain
    };
    assert_eq!(key(tiny), key(plain));
    let px = 1.0 / 96.0;
    for g in [
        GlyphLook { dx: px, ..plain },
        GlyphLook { dy: -px, ..plain },
        GlyphLook {
            blur: 2.0 * px,
            ..plain
        },
        GlyphLook { split: px, ..plain },
        GlyphLook {
            mask: true,
            ..plain
        },
        GlyphLook {
            alpha: 0.99,
            ..plain
        },
    ] {
        assert_ne!(key(g), key(plain), "{g:?}");
    }
    // Blur keys by the box radius it is drawn with and moves sideways by
    // the whole pixels they are drawn at: same key, same image.
    let blur = |p: f32| GlyphLook {
        blur: p * px,
        ..plain
    };
    assert_ne!(key(blur(0.9)), key(blur(1.1)), "radius 0 and 1");
    assert_ne!(key(blur(2.9)), key(blur(3.1)), "radius 1 and 2");
    let side = |p: f32| GlyphLook {
        dx: p * px,
        ..plain
    };
    let s = TextStyle::new("Ab");
    let img = |g: GlyphLook| rasterize(&s, &font("Anton"), 1.0, 1000.0, 0.0, &[g, g]).rgba;
    for (a, b) in [(blur(2.2), blur(2.8)), (side(0.6), side(1.4))] {
        assert_eq!(key(a), key(b), "{a:?}");
        assert!(img(a) == img(b), "{a:?} and {b:?} draw differently");
    }
}

#[test]
fn soft_letters_keep_their_outlines_under_every_fill() {
    let s = TextStyle {
        size: 125.0,
        uppercase: true,
        outline: Some("#000000".into()),
        outline_width: 11.0,
        ..TextStyle::new("hello world")
    };
    let anton = font("Anton");
    // WORLD blurred with box radius 1, which reaches 3 pixels.
    let soft: Vec<GlyphLook> = (0..10)
        .map(|i| GlyphLook {
            blur: if i < 5 { 0.0 } else { 2.5 / 125.0 },
            ..GlyphLook::PLAIN
        })
        .collect();
    let sharp = rasterize(&s, &anton, 1.0, 2000.0, 0.0, &[GlyphLook::PLAIN; 10]);
    let soft = rasterize(&s, &anton, 1.0, 2000.0, 0.0, &soft);
    assert_eq!((soft.width, soft.height), (sharp.width, sharp.height));
    // White fill that is solid 3 pixels all round stays white when blurred,
    // unless the outline of a letter next to it was laid over it.
    let (w, h) = (sharp.width as usize, sharp.height as usize);
    let white = |p: &[u8]| p.iter().all(|&v| v == 255);
    let solid = |x: usize, y: usize| {
        (y - 3..=y + 3).all(|y| span(&sharp, x - 3, y, 7).chunks(4).all(white))
    };
    let (mut inside, mut covered) = (0, 0);
    for y in 3..h - 3 {
        for x in 3..w - 3 {
            if solid(x, y) {
                inside += 1;
                covered += usize::from(pixel(&soft, x, y)[0] < 250);
            }
        }
    }
    assert!(inside > 5000, "{inside}");
    assert_eq!(
        covered, 0,
        "outline over the fill at {covered} of {inside} pixels"
    );
}

#[test]
fn a_wave_reuses_its_images() {
    let s = animated("Wave hello", TextMotion::Wave, 0.1);
    let keys: std::collections::HashSet<u64> = (0..600)
        .map(|f| {
            let mut h = std::hash::DefaultHasher::new();
            hash_looks(&glyph_looks(&s, f as f64 / 30.0, 30.0), 96.0, &mut h);
            h.finish()
        })
        .collect();
    // A smooth wave at 30 fps would need 300 images, more than the cache
    // holds, so every frame would draw the text again.
    assert!(keys.len() <= 96, "{} images", keys.len());
}
