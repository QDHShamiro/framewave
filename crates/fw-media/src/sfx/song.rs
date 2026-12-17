//! The demo song behind `framewave sfx beat`: a calm intro, a four-bar build
//! (snare roll and riser), a drop with kick, clap and sub bass, and a fading
//! outro. The drop is easy to find: the 30-160 Hz band jumps when it starts.

use std::f64::consts::PI;

use anyhow::{Result, bail};

use super::FS;
use super::synth::{Osc, Saw, boom, clap, crash, hat, kick, riser, snare};
use crate::dsp::{Biquad, Rng, Shape};

/// Tempo and form of the demo song.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Song {
    /// Beats per minute.
    pub bpm: f64,
    /// Length in bars of four beats.
    pub bars: u32,
    /// Bar the drop starts on, counting from 1.
    pub drop: u32,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Section {
    Intro,
    Build,
    Drop,
    Outro,
}

impl Song {
    pub const DEFAULT: Song = Song {
        bpm: 124.0,
        bars: 24,
        drop: 9,
    };

    /// Seconds per bar.
    pub fn bar(&self) -> f64 {
        240.0 / self.bpm
    }

    pub fn duration(&self) -> f64 {
        self.bars as f64 * self.bar()
    }

    /// Seconds from the start to the first beat of the drop.
    pub fn drop_time(&self) -> f64 {
        (self.drop - 1) as f64 * self.bar()
    }

    pub fn check(&self) -> Result<()> {
        if !(60.0..=200.0).contains(&self.bpm) {
            bail!("--bpm {} is out of range: use 60 to 200", self.bpm);
        }
        if !(6..=256).contains(&self.bars) {
            bail!("--bars {} is out of range: use 6 to 256", self.bars);
        }
        let last = self.outro();
        if !(2..=last).contains(&self.drop) {
            bail!(
                "--drop {} is out of range: use bar 2 to {last} (bars count from 1 and the last 4 of the {} bars are the outro)",
                self.drop,
                self.bars
            );
        }
        Ok(())
    }

    /// First bar of the outro, counting from 0.
    fn outro(&self) -> u32 {
        self.bars - 4
    }

    /// Section of bar `b`, counting from 0.
    fn section(&self, b: u32) -> Section {
        let drop = self.drop - 1;
        if b >= self.outro() {
            Section::Outro
        } else if b >= drop {
            Section::Drop
        } else if b + 4 >= drop {
            Section::Build
        } else {
            Section::Intro
        }
    }
}

/// Note frequencies (Hz) of the chords Am, F, C, G and Em.
const CHORDS: [[f64; 3]; 5] = [
    [220.0, 261.63, 329.63],
    [174.61, 220.0, 261.63],
    [196.0, 261.63, 329.63],
    [196.0, 246.94, 293.66],
    [196.0, 246.94, 329.63],
];

/// Bass root of each chord (Hz), all between 41 and 66 Hz.
const ROOTS: [f64; 5] = [55.0, 43.65, 65.41, 49.0, 41.2];

/// Four-bar chord loops, one per seed: Am F C G, Am C G F, Am F G Em.
const LOOPS: [[usize; 4]; 3] = [[0, 1, 2, 3], [0, 2, 3, 1], [0, 1, 3, 4]];

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Part {
    Kick,
    Clap,
    Hat,
    OpenHat,
    Snare,
    Crash,
    Boom,
}

/// One drum hit.
#[derive(Debug, Clone, Copy)]
struct Event {
    /// Seconds from the start.
    at: f64,
    part: Part,
    /// Loudness from 0 to 1.
    vel: f64,
}

/// Every drum hit of the song.
fn arrange(song: &Song) -> Vec<Event> {
    let beat = song.bar() / 4.0;
    let drop = song.drop - 1;
    let mut events = Vec::new();
    for b in 0..song.bars {
        let t0 = b as f64 * song.bar();
        let mut add = |beats: f64, part, vel| {
            events.push(Event {
                at: t0 + beats * beat,
                part,
                vel,
            })
        };
        match song.section(b) {
            Section::Intro | Section::Outro => {
                for i in 0..8 {
                    add(i as f64 / 2.0, Part::Hat, [0.6, 0.9][i % 2]);
                }
            }
            Section::Build => {
                // 4, 8, 16 and then 32 hits a bar, louder and louder.
                let k = 4 - (drop - b);
                let hits = 4 << k;
                for i in 0..hits {
                    let u = (k as f64 + i as f64 / hits as f64) / 4.0;
                    add(4.0 * i as f64 / hits as f64, Part::Snare, 0.3 + 0.7 * u);
                }
                for i in 0..8 {
                    add(i as f64 / 2.0, Part::Hat, 0.5);
                }
            }
            Section::Drop => {
                for i in 0..4 {
                    add(i as f64, Part::Kick, 1.0);
                    if i % 2 == 1 {
                        add(i as f64, Part::Clap, 1.0);
                    }
                }
                for i in 0..16 {
                    let (part, vel) = match i % 4 {
                        0 => (Part::Hat, 0.9),
                        2 => (Part::OpenHat, 1.0),
                        _ => (Part::Hat, 0.55),
                    };
                    add(i as f64 / 4.0, part, vel);
                }
                if b == drop {
                    add(0.0, Part::Crash, 1.0);
                    add(0.0, Part::Boom, 1.0);
                } else if (b - drop).is_multiple_of(8) {
                    add(0.0, Part::Crash, 0.8);
                }
            }
        }
    }
    events
}

/// The drum sounds, each peaking at 1.
struct Kit {
    kick: Vec<f64>,
    clap: Vec<f64>,
    snare: Vec<f64>,
    hats: [Vec<f64>; 4],
    open_hat: Vec<f64>,
    crash: Vec<f64>,
    boom: Vec<f64>,
}

impl Kit {
    fn new(m: f64, rng: &mut Rng) -> Kit {
        let len = |secs: f64| (secs * FS) as usize;
        Kit {
            kick: one_shot(kick(len(0.35), m, rng)),
            clap: one_shot(clap(len(0.25), m, rng)),
            snare: one_shot(snare(len(0.2), 0.2, m, rng)),
            hats: [(); 4].map(|_| one_shot(hat(len(0.08), 0.015, m, rng))),
            open_hat: one_shot(hat(len(0.3), 0.1, m, rng)),
            crash: one_shot(crash(len(1.6), m, rng)),
            boom: one_shot(boom(len(1.1), 1.1, m, rng)),
        }
    }

    /// Sound and level of a part; closed hats rotate through four takes.
    fn sound(&self, part: Part, rng: &mut Rng) -> (&[f64], f64) {
        match part {
            Part::Kick => (&self.kick, 0.9),
            Part::Clap => (&self.clap, 0.4),
            Part::Hat => (&self.hats[(rng.next_u64() % 4) as usize], 0.16),
            Part::OpenHat => (&self.open_hat, 0.12),
            Part::Snare => (&self.snare, 0.45),
            Part::Crash => (&self.crash, 0.22),
            Part::Boom => (&self.boom, 0.7),
        }
    }
}

/// Fades the ends (0.5 ms in, 5 ms out) and scales the peak to 1.
fn one_shot(mut v: Vec<f64>) -> Vec<f64> {
    let n = v.len();
    let (fade_in, fade_out) = ((0.0005 * FS) as usize, (0.005 * FS) as usize);
    for (j, s) in v.iter_mut().take(fade_in).enumerate() {
        *s *= 0.5 - 0.5 * (PI * j as f64 / fade_in as f64).cos();
    }
    let tail = n.saturating_sub(fade_out);
    for (j, s) in v[tail..].iter_mut().enumerate() {
        *s *= 0.5 + 0.5 * (PI * (j + 1) as f64 / (n - tail) as f64).cos();
    }
    let peak = v.iter().fold(0.0f64, |a, x| a.max(x.abs()));
    if peak > 0.0 {
        v.iter_mut().for_each(|x| *x /= peak);
    }
    v
}

/// Soft pad: each chord note as a saw per side, detuned against each
/// other, filtered to 150-1600 Hz so it stays out of the bass band.
fn pad(song: &Song, chords: &[usize; 4], m: f64, rng: &mut Rng) -> [Vec<f64>; 2] {
    let n = (song.duration() * FS).round() as usize;
    let mut out = [vec![0.0; n], vec![0.0; n]];
    let (hold, release) = (song.bar(), 0.35);
    for b in 0..song.bars {
        let (attack, level) = match song.section(b) {
            Section::Intro | Section::Outro => (0.25, 1.0),
            Section::Build => (0.06, 0.7),
            Section::Drop => (0.06, 0.55),
        };
        let start = (b as f64 * hold * FS).round() as usize;
        let end = n.min(start + ((hold + release) * FS) as usize);
        for f in CHORDS[chords[b as usize % 4]] {
            for (side, cents) in out.iter_mut().zip([-8.0, 8.0]) {
                let freq = f * m * 2f64.powf(cents / 1200.0);
                let mut saw = Saw(rng.unit());
                for (j, s) in side[start..end].iter_mut().enumerate() {
                    let t = j as f64 / FS;
                    let fade = (1.0 - (t - hold).max(0.0) / release).max(0.0);
                    *s += 0.06 * level * (t / attack).min(1.0) * fade * saw.next(freq);
                }
            }
        }
    }
    for side in &mut out {
        let mut lp = Biquad::rbj(Shape::LowPass, 1600.0, 0.7, FS);
        let mut hp = Biquad::rbj(Shape::HighPass, 150.0, 0.7, FS);
        side.iter_mut().for_each(|s| *s = hp.run(lp.run(*s)));
    }
    out
}

/// Sub bass on the chord roots, only during the drop, ducking under each
/// kick; it fades in over 5 ms at the drop and out over 20 ms after it.
fn bass(song: &Song, chords: &[usize; 4], m: f64, mix: &mut [Vec<f64>; 2]) {
    let beat = song.bar() / 4.0;
    let (from, to) = (song.drop_time(), song.outro() as f64 * song.bar());
    let mut osc = Osc(0.0);
    let first = (from * FS).round() as usize;
    let last = ((to + 0.02) * FS).round() as usize;
    let [left, right] = mix;
    let both = left.iter_mut().zip(right.iter_mut()).enumerate();
    for (i, (l, r)) in both.take(last).skip(first) {
        let t = i as f64 / FS;
        let bar = ((t / song.bar()) as u32).min(song.outro() - 1);
        let p = 2.0 * PI * osc.step(ROOTS[chords[bar as usize % 4]] * m);
        let since = (t - from) % beat;
        let duck = 1.0 - 0.75 * (1.0 - (-since / 0.004).exp()) * (-since / 0.09).exp();
        let gate = ((t - from) / 0.005).min(1.0) * ((to + 0.02 - t) / 0.02).clamp(0.0, 1.0);
        let v = 0.42 * (p.sin() + 0.3 * (2.0 * p).sin()) * duck * gate;
        *l += v;
        *r += v;
    }
}

/// Adds the riser to `bus` so that it ends exactly on the drop.
fn place_riser(bus: &mut [f64], song: &Song, m: f64, rng: &mut Rng) {
    let end = ((song.drop_time() * FS).round() as usize).min(bus.len());
    let bars = (song.drop - 1).min(4) as f64;
    let len = (((bars * song.bar()) * FS).round() as usize).min(end);
    let sound = one_shot(riser(len, len as f64 / FS, m, rng));
    add(&mut bus[end - len..end], 0, &sound, 0.5);
}

/// Mixes `sound` into `bus` from sample `at` on, scaled by `gain`.
fn add(bus: &mut [f64], at: usize, sound: &[f64], gain: f64) {
    if let Some(dst) = bus.get_mut(at..) {
        dst.iter_mut().zip(sound).for_each(|(o, s)| *o += s * gain);
    }
}

/// The whole song as left and right channels, peaking near 1.
pub(super) fn render(song: &Song, m: f64, rng: &mut Rng) -> [Vec<f64>; 2] {
    let chords = LOOPS[(rng.next_u64() % 3) as usize];
    let kit = Kit::new(m, rng);
    let mut mix = pad(song, &chords, m, rng);
    let n = mix[0].len();
    // Snare roll and riser go through their own high-pass, so the build
    // adds nothing to the bass band and the drop stands out.
    let mut build = vec![0.0; n];
    for e in arrange(song) {
        let (sound, level) = kit.sound(e.part, rng);
        let at = (e.at * FS).round() as usize;
        if e.part == Part::Snare {
            add(&mut build, at, sound, level * e.vel);
        } else {
            mix.iter_mut()
                .for_each(|side| add(side, at, sound, level * e.vel));
        }
    }
    place_riser(&mut build, song, m, rng);
    let mut hp = [Biquad::rbj(Shape::HighPass, 250.0, 0.7, FS); 2];
    for (i, x) in build.into_iter().enumerate() {
        let [a, b] = &mut hp;
        let y = b.run(a.run(x));
        mix[0][i] += y;
        mix[1][i] += y;
    }
    bass(song, &chords, m, &mut mix);
    let outro = ((song.outro() as f64 * song.bar() * FS).round() as usize).min(n);
    for side in &mut mix {
        for (j, s) in side[outro..].iter_mut().enumerate() {
            *s *= 0.5 + 0.5 * (PI * j as f64 / (n - outro) as f64).cos();
        }
    }
    let peak = mix.iter().flatten().fold(0.0f64, |a, v| a.max(v.abs()));
    let norm = if peak > 0.0 { 1.5 / peak } else { 0.0 };
    for s in mix.iter_mut().flatten() {
        *s = (*s * norm).tanh() / 1.5f64.tanh();
    }
    mix
}

#[cfg(test)]
mod tests {
    use std::sync::OnceLock;

    use super::*;
    use crate::sfx::{Kind, Params, Sound, Spec};

    fn default_song() -> &'static Sound {
        static SONG: OnceLock<Sound> = OnceLock::new();
        SONG.get_or_init(|| Spec::new(Kind::Beat, &Params::default()).unwrap().render())
    }

    /// Left channel filtered to `lo`-`hi` Hz (two high-passes, two low-passes).
    fn band(s: &Sound, lo: f64, hi: f64) -> Vec<f64> {
        let mut f = [
            Biquad::rbj(Shape::HighPass, lo, 0.7, FS),
            Biquad::rbj(Shape::HighPass, lo, 0.7, FS),
            Biquad::rbj(Shape::LowPass, hi, 0.7, FS),
            Biquad::rbj(Shape::LowPass, hi, 0.7, FS),
        ];
        s.samples
            .iter()
            .step_by(2)
            .map(|v| f.iter_mut().fold(*v as f64, |x, f| f.run(x)))
            .collect()
    }

    /// RMS level in dB between two times.
    fn level(x: &[f64], from: f64, to: f64) -> f64 {
        let part = &x[(from * FS) as usize..(to * FS) as usize];
        let power = part.iter().map(|v| v * v).sum::<f64>() / part.len() as f64;
        10.0 * (power + 1e-20).log10()
    }

    #[test]
    fn drop_lifts_the_bass_band_and_keeps_it() {
        let song = Song::DEFAULT;
        let sound = default_song();
        assert_eq!(
            sound.samples.len() / 2,
            (song.duration() * FS).round() as usize
        );
        assert_eq!(sound.hit, song.drop_time());
        let bass = band(sound, 30.0, 160.0);
        let (drop, beat) = (song.drop_time(), song.bar() / 4.0);
        let before = level(&bass, drop - 2.0 * beat, drop);
        let after = level(&bass, drop, drop + 2.0 * beat);
        assert!(
            after > before + 15.0,
            "before {before:.1} dB, after {after:.1} dB"
        );
        let end = song.outro() as f64 * song.bar();
        for bar in song.drop - 1..song.outro() {
            let t = bar as f64 * song.bar();
            let l = level(&bass, t, t + song.bar());
            assert!(l > before + 15.0, "bar {} is {l:.1} dB", bar + 1);
        }
        let outro = level(&bass, end, song.duration());
        assert!(outro < after - 20.0, "outro {outro:.1} dB");
    }

    #[test]
    fn build_rises_into_the_drop_with_a_riser() {
        let song = Song::DEFAULT;
        let drop = (song.drop_time() * FS).round() as usize;
        let mut bus = vec![0.0; drop + 4800];
        place_riser(&mut bus, &song, 1.0, &mut Rng::new(3));
        assert!(
            bus[drop..].iter().all(|v| *v == 0.0),
            "nothing after the drop"
        );
        let start = drop - (4.0 * song.bar() * FS).round() as usize;
        assert!(
            bus[start..start + 4800].iter().all(|v| v.abs() < 0.01),
            "starts quietly"
        );
        let end = bus[drop - 480..drop]
            .iter()
            .fold(0.0f64, |a, v| a.max(v.abs()));
        assert!(end > 0.3, "loud right before the drop: {end}");
        let high = band(default_song(), 2000.0, 12_000.0);
        let beat = song.bar() / 4.0;
        let t = song.drop_time();
        let first = level(&high, t - 16.0 * beat, t - 15.0 * beat);
        let last = level(&high, t - beat, t);
        assert!(last > first + 10.0, "build {first:.1} -> {last:.1} dB");
    }

    #[test]
    fn outro_has_no_kick_and_fades_out() {
        let song = Song::DEFAULT;
        let outro = song.outro() as f64 * song.bar();
        let events = arrange(&song);
        assert!(
            !events
                .iter()
                .any(|e| e.part == Part::Kick && e.at >= outro - 1e-9)
        );
        let kicks = events.iter().filter(|e| e.part == Part::Kick).count();
        assert_eq!(kicks as u32, 4 * (song.outro() - (song.drop - 1)));
        let tail = &default_song().samples[default_song().samples.len() - 9600..];
        assert!(tail.iter().all(|v| v.abs() < 0.02), "faded out");
    }

    #[test]
    fn same_seed_same_song() {
        let short = Params {
            bpm: Some(180.0),
            bars: Some(6),
            drop: Some(2),
            ..Params::default()
        };
        let a = Spec::new(Kind::Beat, &short).unwrap().render();
        let b = Spec::new(Kind::Beat, &short).unwrap().render();
        assert_eq!(a.samples, b.samples);
        let c = Spec::new(
            Kind::Beat,
            &Params {
                seed: Some(5),
                ..short
            },
        )
        .unwrap()
        .render();
        assert_ne!(a.samples, c.samples);
        assert!(a.samples.iter().all(|v| v.is_finite() && v.abs() <= 1.0));
    }
}
