use super::*;
use crate::loudness::tests::{RATE, measure, sine};

/// Noise, a low tone and short loud hits: needs gain and limiting.
fn test_mix() -> Vec<f32> {
    let mut rng = crate::dsp::Rng::new(3);
    let n = 8 * RATE as usize;
    let mut out = Vec::with_capacity(2 * n);
    for i in 0..n {
        let t = i as f64 / RATE as f64;
        let since = i % (RATE as usize / 2);
        let hit = if since < 480 {
            0.3 * (2.0 * std::f64::consts::PI * 90.0 * t).sin()
        } else {
            0.0
        };
        let tone = 0.03 * (2.0 * std::f64::consts::PI * 110.0 * t).sin();
        out.push((0.02 * rng.noise() + tone + hit) as f32);
        out.push((0.02 * rng.noise() + tone + hit) as f32);
    }
    out
}

fn master(s: &[f32], m: Master) -> (Vec<f32>, MasterReport) {
    let mut pass = |sink: &mut Sink| -> Result<()> {
        for b in s.chunks(9600) {
            sink(b)?;
        }
        Ok(())
    };
    let p = plan(m, RATE, &mut pass).unwrap();
    let mut out = Vec::new();
    let r = p
        .run(RATE, &mut pass, &mut |b| {
            out.extend_from_slice(b);
            Ok(())
        })
        .unwrap();
    (out, r)
}

#[test]
fn mastering_hits_the_target_under_the_ceiling() {
    let mix = test_mix();
    let m = Master {
        lufs: -14.0,
        true_peak: -1.5,
    };
    let (out, report) = master(&mix, m);
    assert_eq!(out.len(), mix.len(), "same length");
    let got = measure(&out);
    let (l, tp) = (got.lufs.unwrap(), got.true_peak.unwrap());
    assert!((l + 14.0).abs() < 0.5, "loudness {l} {report:?}");
    assert!(tp <= -1.5 + 0.2, "true peak {tp} {report:?}");
    let before = measure(&mix).true_peak.unwrap();
    assert!(before + report.gain_db > -1.0, "it had to limit");
    assert_eq!(report.output.lufs, Some((l * 100.0).round() / 100.0));
}

#[test]
fn quiet_mix_only_gets_gain() {
    // A plain tone far under the ceiling: exact gain, nothing limited,
    // and no delay.
    let mix = sine(440.0, 0.1, 3.0, 0.0);
    let before = measure(&mix).lufs.unwrap();
    let m = Master {
        lufs: before + 6.0,
        true_peak: -1.0,
    };
    let (out, report) = master(&mix, m);
    assert!((report.gain_db - 6.0).abs() < 0.01);
    let g = 10f64.powf(report.gain_db / 20.0);
    let worst = mix
        .iter()
        .zip(&out)
        .map(|(a, b)| (*a as f64 * g - *b as f64).abs())
        .fold(0.0, f64::max);
    assert!(worst < 1e-6, "{worst}");
}

#[test]
fn silence_passes_unchanged() {
    let mix = vec![0.0f32; 2 * RATE as usize];
    let m = Master {
        lufs: -14.0,
        true_peak: -1.5,
    };
    let (out, report) = master(&mix, m);
    assert_eq!(out, mix);
    assert_eq!(report.gain_db, 0.0);
    assert_eq!(report.output.lufs, None);
}

#[test]
fn next_encode_makes_up_for_the_encoder() {
    let asked = Master {
        lufs: -14.0,
        true_peak: -1.5,
    };
    let m = |lufs, tp| Measurement {
        lufs: Some(lufs),
        true_peak: Some(tp),
        sample_peak: Some(tp),
        duration: 10.0,
    };
    let near = |a: f64, b: f64| (a - b).abs() < 1e-9;
    // On target and under the ceiling: done.
    assert_eq!(
        retarget(asked, asked, &m(-14.0, -1.5), &m(-14.1, -1.45)),
        None
    );
    assert_eq!(miss(asked, &m(-14.15, -1.45)), 0.0);
    // Over the ceiling: the encoder added 0.3 dB, the limit goes 0.4 lower.
    let next = retarget(asked, asked, &m(-14.0, -1.5), &m(-14.3, -1.2)).unwrap();
    assert!(
        near(next.true_peak, -1.9) && near(next.lufs, -14.0),
        "{next:?}"
    );
    // Under it but 0.55 LU short: the loudness goes up, the limit stays.
    let again = retarget(asked, next, &m(-13.95, -1.9), &m(-14.5, -1.45)).unwrap();
    assert!(
        near(again.true_peak, -1.9) && near(again.lufs, -13.45),
        "{again:?}"
    );
    // A mix the limiter cannot lift is not encoded again for nothing.
    assert_eq!(
        retarget(asked, asked, &m(-20.0, -1.5), &m(-20.04, -1.5)),
        None
    );
    // Peaks over the ceiling weigh more than loudness off the target.
    assert!(miss(asked, &m(-14.0, -1.2)) > miss(asked, &m(-14.6, -1.5)));
}

#[test]
fn bad_settings_never_master_over_full_scale() {
    let target = |lufs, true_peak| Some(Master { lufs, true_peak });
    let mut s = Settings::default();
    assert_eq!(Master::from_settings(&s), None);
    s.loudness = Some(0.0);
    assert_eq!(Master::from_settings(&s), None, "0 is off");
    s.loudness = Some(-14.0);
    assert_eq!(Master::from_settings(&s), target(-14.0, -1.5));
    // NaN only comes from code; it gets the quietest bound.
    s.loudness = Some(f64::NAN);
    s.true_peak = f64::NAN;
    assert_eq!(Master::from_settings(&s), target(-40.0, -9.0));
    // A hand-edited file asks for +3 LUFS under a +4 dBTP ceiling.
    s.loudness = Some(3.0);
    s.true_peak = 4.0;
    let held = Master::from_settings(&s);
    assert_eq!(held, target(-5.0, 0.0));
    let (out, report) = master(&test_mix(), held.unwrap());
    let tp = measure(&out).true_peak.unwrap();
    assert!(tp <= 0.2, "true peak {tp} {report:?}");
}
