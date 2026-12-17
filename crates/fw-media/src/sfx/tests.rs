use super::*;

pub(crate) fn spec(kind: Kind, p: Params) -> Spec {
    Spec::new(kind, &p).unwrap()
}

/// Time of the loudest `win`-second window (its centre), 1 ms steps.
fn loudest(s: &Sound, win: f64) -> f64 {
    let frames = s.samples.len() / 2;
    let w = (win * FS) as usize;
    let hop = 48;
    let power = |i: usize| -> f64 {
        s.samples[2 * i..2 * (i + w)]
            .iter()
            .map(|v| (*v as f64).powi(2))
            .sum()
    };
    let mut best = (0.0, 0);
    let mut i = 0;
    while i + w <= frames {
        let p = power(i);
        if p > best.0 {
            best = (p, i);
        }
        i += hop;
    }
    (best.1 + w / 2) as f64 / FS
}

fn effects() -> impl Iterator<Item = Kind> {
    Kind::ALL.into_iter().filter(|k| *k != Kind::Beat)
}

#[test]
fn same_parameters_give_the_same_sound() {
    for k in effects() {
        let a = spec(k, Params::default()).render();
        let b = spec(k, Params::default()).render();
        assert_eq!(a.samples, b.samples, "{k:?}");
        let other = Params {
            seed: Some(2),
            ..Params::default()
        };
        let c = spec(k, other).render();
        assert_ne!(a.samples, c.samples, "{k:?} ignores the seed");
    }
}

#[test]
fn sounds_are_clean_exact_and_at_their_gain() {
    let variants = [
        Params::default(),
        Params {
            pitch: Some(12.0),
            pan: Some(Pan::LeftToRight),
            gain: Some(-20.0),
            seed: Some(9),
            ..Params::default()
        },
        Params {
            pitch: Some(-12.0),
            pan: Some(Pan::At(-0.5)),
            ..Params::default()
        },
    ];
    for k in effects() {
        let (lo, hi) = k.dur_range().unwrap();
        for (i, p) in variants.iter().enumerate() {
            for dur in [None, Some(lo), Some(hi.min(4.0))] {
                let s = spec(k, Params { dur, ..p.clone() });
                let sound = s.render();
                let want = s.dur * FS;
                let frames = (sound.samples.len() / 2) as f64;
                assert!((frames - want).abs() <= 1.0, "{k:?} {frames} vs {want}");
                assert!(
                    sound
                        .samples
                        .iter()
                        .all(|v| v.is_finite() && v.abs() <= 1.0)
                );
                let peak = sound.samples.iter().fold(0f32, |a, v| a.max(v.abs()));
                let db = 20.0 * (peak as f64).log10();
                assert!((db - s.gain).abs() < 0.01, "{k:?} variant {i}: peak {db}");
                // Silent first and last sample: no click.
                let n = sound.samples.len();
                assert!(
                    sound.samples[..2]
                        .iter()
                        .chain(&sound.samples[n - 2..])
                        .all(|v| v.abs() < 1e-6)
                );
            }
        }
    }
}

#[test]
fn hit_time_is_the_loudest_moment() {
    for k in effects() {
        for seed in 1..=4 {
            for dur in [None, k.dur_range().map(|r| r.1.min(2.5))] {
                let s = spec(
                    k,
                    Params {
                        seed: Some(seed),
                        dur,
                        ..Params::default()
                    },
                );
                let sound = s.render();
                let win = (s.dur / 2.0).min(0.01);
                let at = loudest(&sound, win);
                assert!(
                    (at - sound.hit).abs() <= 0.01,
                    "{k:?} seed {seed} dur {}: loudest at {at:.4}, hit {:.4}",
                    s.dur,
                    sound.hit
                );
            }
        }
    }
}

#[test]
fn riser_gets_louder_to_its_end() {
    let sound = spec(Kind::Riser, Params::default()).render();
    let n = sound.samples.len() / 4;
    let rms: Vec<f64> = sound
        .samples
        .chunks(n)
        .take(4)
        .map(|c| c.iter().map(|v| (*v as f64).powi(2)).sum::<f64>() / c.len() as f64)
        .collect();
    assert!(rms.windows(2).all(|w| w[1] > 2.0 * w[0]), "{rms:?}");
    assert_eq!(sound.hit, sound.duration());
}

#[test]
fn pop_and_click_are_short() {
    for (k, max) in [(Kind::Pop, 0.06), (Kind::Click, 0.015)] {
        let sound = spec(k, Params::default()).render();
        assert!(sound.duration() <= max, "{k:?} {}", sound.duration());
        // Most of the energy comes right away.
        let e: Vec<f64> = sound.samples.iter().map(|v| (*v as f64).powi(2)).collect();
        let total: f64 = e.iter().sum();
        let first: f64 = e[..e.len() / 2].iter().sum();
        assert!(first > 0.8 * total, "{k:?}");
    }
}

#[test]
fn pan_places_and_sweeps() {
    let left = spec(
        Kind::Snare,
        Params {
            pan: Some(Pan::At(-1.0)),
            ..Params::default()
        },
    )
    .render();
    assert!(
        left.samples
            .iter()
            .skip(1)
            .step_by(2)
            .all(|v| v.abs() < 1e-6)
    );
    let sweep = spec(
        Kind::Whoosh,
        Params {
            pan: Some(Pan::LeftToRight),
            ..Params::default()
        },
    )
    .render();
    // Centred on the hit, left well before it, right well after it.
    let frame = |t: f64| 2 * (t * FS) as usize;
    let d = sweep.duration();
    let before = &sweep.samples[..frame(sweep.hit - 0.2 * d)];
    let after = &sweep.samples[frame(sweep.hit + 0.2 * d)..];
    let energy = |part: &[f32], c: usize| -> f64 {
        part.iter()
            .skip(c)
            .step_by(2)
            .map(|v| (*v as f64).powi(2))
            .sum()
    };
    assert!(energy(before, 0) > 3.0 * energy(before, 1));
    assert!(energy(after, 1) > 3.0 * energy(after, 0));
}

#[test]
fn bad_values_say_what_is_valid() {
    let err = |k: Kind, p: Params| Spec::new(k, &p).unwrap_err().to_string();
    let e = err(
        Kind::Pop,
        Params {
            dur: Some(3.0),
            ..Params::default()
        },
    );
    assert!(e.contains("0.01 to 0.2"), "{e}");
    let e = err(
        Kind::Hit,
        Params {
            gain: Some(3.0),
            ..Params::default()
        },
    );
    assert!(e.contains("-60 to 0"), "{e}");
    let e = err(
        Kind::Beat,
        Params {
            drop: Some(30),
            ..Params::default()
        },
    );
    assert!(e.contains("--drop"), "{e}");
    assert!(
        Kind::parse("zap")
            .unwrap_err()
            .to_string()
            .contains("whoosh")
    );
    assert!(Pan::parse("up").unwrap_err().to_string().contains("lr"));
    assert_eq!(Pan::parse("RL").unwrap(), Pan::RightToLeft);
    assert_eq!(Pan::parse("-0.5").unwrap(), Pan::At(-0.5));
}

#[test]
fn file_name_follows_the_parameters() {
    let a = spec(Kind::Whoosh, Params::default());
    assert_eq!(
        a.file_name(),
        spec(Kind::Whoosh, Params::default()).file_name()
    );
    assert!(a.file_name().starts_with("whoosh-") && a.file_name().ends_with(".wav"));
    let b = spec(
        Kind::Whoosh,
        Params {
            gain: Some(-7.0),
            ..Params::default()
        },
    );
    assert_ne!(a.file_name(), b.file_name());
}

#[test]
fn wav_header_and_stereo_layout() {
    let b = wav_bytes(&[0.5, -0.25, 1.0, -1.0], 48_000);
    assert_eq!(b.len(), 44 + 8);
    assert_eq!(&b[0..4], b"RIFF");
    assert_eq!(u32::from_le_bytes(b[4..8].try_into().unwrap()), 36 + 8);
    assert_eq!(&b[8..16], b"WAVEfmt ");
    assert_eq!(u16::from_le_bytes([b[20], b[21]]), 1, "PCM");
    assert_eq!(u16::from_le_bytes([b[22], b[23]]), 2, "stereo");
    assert_eq!(u32::from_le_bytes(b[24..28].try_into().unwrap()), 48_000);
    assert_eq!(u32::from_le_bytes(b[28..32].try_into().unwrap()), 192_000);
    assert_eq!(u16::from_le_bytes([b[32], b[33]]), 4);
    assert_eq!(u16::from_le_bytes([b[34], b[35]]), 16);
    assert_eq!(&b[36..40], b"data");
    assert_eq!(u32::from_le_bytes(b[40..44].try_into().unwrap()), 8);
    let s: Vec<i16> = b[44..]
        .chunks(2)
        .map(|c| i16::from_le_bytes([c[0], c[1]]))
        .collect();
    assert_eq!(s, [16384, -8192, 32767, -32767], "left, right, left, right");
}
