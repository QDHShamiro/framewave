//! The sound recipes: each makes one mono effect, sample by sample.

use std::f64::consts::PI;

use super::FS;
use crate::dsp::{Biquad, Rng, Shape};

/// White noise through a filter, held at a steady level so only the
/// envelope shapes the loudness (5 ms level follower).
pub(super) struct SteadyNoise {
    shape: Shape,
    q: f64,
    filters: [Biquad; 2],
    power: f64,
}

impl SteadyNoise {
    pub(super) fn new(shape: Shape, freq: f64, q: f64, rng: &mut Rng) -> SteadyNoise {
        let f = Biquad::rbj(shape, freq, q, FS);
        let mut s = SteadyNoise {
            shape,
            q,
            filters: [f, f],
            power: 0.1,
        };
        // Settle the filters and the level before the sound starts.
        for _ in 0..2048 {
            s.next(rng);
        }
        s
    }

    pub(super) fn tune(&mut self, freq: f64) {
        for f in &mut self.filters {
            f.tune(self.shape, freq, self.q, FS);
        }
    }

    pub(super) fn next(&mut self, rng: &mut Rng) -> f64 {
        let [a, b] = &mut self.filters;
        let y = b.run(a.run(rng.noise()));
        self.power += (y * y - self.power) * (1.0 - (-1.0 / (0.005 * FS)).exp());
        y / (self.power.sqrt() + 1e-9)
    }
}

/// Extra level at the attack, fading over about 12 ms, so the start is
/// clearly the loudest moment however long the tail is.
fn punch(t: f64, amount: f64) -> f64 {
    1.0 + amount * (-t / 0.012).exp()
}

/// Phase steps of a sine oscillator.
pub(super) struct Osc(pub(super) f64);

impl Osc {
    /// Next phase (in turns) at `freq` Hz.
    pub(super) fn step(&mut self, freq: f64) -> f64 {
        let p = self.0;
        self.0 = (self.0 + freq / FS).fract();
        p
    }

    pub(super) fn sine(&mut self, freq: f64) -> f64 {
        (2.0 * PI * self.step(freq)).sin()
    }
}

/// Whoosh and swish: band-passed noise sweeping `from` -> `peak` -> `to`
/// Hz, swelling to a short accent at the hit.
pub(super) fn swoosh(
    n: usize,
    d: f64,
    hit: f64,
    [from, peak, to]: [f64; 3],
    rng: &mut Rng,
) -> Vec<f64> {
    let mut noise = SteadyNoise::new(Shape::BandPass, from, 1.2, rng);
    let after = (d - hit).max(1e-3);
    (0..n)
        .map(|i| {
            let t = i as f64 / FS;
            let (freq, base) = if t <= hit {
                let u = t / hit;
                (from * (peak / from).powf(u.powf(1.5)), u * u)
            } else {
                let u = ((t - hit) / after).min(1.0);
                (peak * (to / peak).powf(u.powf(0.7)), (1.0 - u) * (1.0 - u))
            };
            if i % 16 == 0 {
                noise.tune(freq);
            }
            let accent = 1.0 + 0.8 * (-(t - hit).abs() / 0.015).exp();
            noise.next(rng) * base * accent
        })
        .collect()
}

/// Hit: noise transient, triangle 220 -> 55 Hz and sub 60 -> 30 Hz.
pub(super) fn impact(n: usize, d: f64, m: f64, rng: &mut Rng) -> Vec<f64> {
    let stretch = d / 0.6;
    let mut hp = Biquad::rbj(Shape::HighPass, 1500.0, 0.7, FS);
    let (mut tri, mut sub) = (Osc(0.0), Osc(0.25));
    (0..n)
        .map(|i| {
            let t = i as f64 / FS;
            let p = tri.step(m * (55.0 + 165.0 * (-t / 0.04).exp()));
            let triangle = 4.0 * (p - 0.5).abs() - 1.0;
            let low = sub.sine(m * (30.0 + 30.0 * (-t / 0.08).exp()));
            let click = hp.run(rng.noise()) * (-t / 0.003).exp();
            let x = 0.5 * click
                + 0.6 * triangle * (-t / (0.15 * stretch)).exp()
                + 0.9 * low * (-t / (0.25 * stretch)).exp();
            (1.2 * x).tanh() * punch(t, 0.8)
        })
        .collect()
}

/// Boom: a sine falling from 110 Hz to 40-55 Hz, saturated, with a soft
/// click and a low rumble.
pub(super) fn boom(n: usize, d: f64, m: f64, rng: &mut Rng) -> Vec<f64> {
    let end = rng.range(42.0, 55.0) * m;
    let stretch = d / 1.1;
    let mut lp = Biquad::rbj(Shape::LowPass, 2500.0, 0.7, FS);
    let mut rumble = Biquad::rbj(Shape::LowPass, 110.0 * m, 0.7, FS);
    let mut osc = Osc(0.25);
    (0..n)
        .map(|i| {
            let t = i as f64 / FS;
            let body = osc.sine(end + (110.0 * m - end) * (-t / 0.05).exp());
            let click = lp.run(rng.noise()) * (-t / 0.004).exp();
            let low = rumble.run(rng.noise()) * (-t / (0.5 * d)).exp();
            let x = 0.9 * (1.6 * body).tanh() * (-t / (0.35 * stretch)).exp();
            (x + 0.4 * click + 2.0 * low) * punch(t, 0.8)
        })
        .collect()
}

/// Riser: high-passed noise sweeping 150 Hz -> 10 kHz and a tone rising
/// three octaves, both swelling to the very end.
pub(super) fn riser(n: usize, d: f64, m: f64, rng: &mut Rng) -> Vec<f64> {
    let mut noise = SteadyNoise::new(Shape::HighPass, 150.0 * m, 0.9, rng);
    let mut osc = Osc(0.0);
    (0..n)
        .map(|i| {
            let t = i as f64 / FS;
            let u = t / d;
            if i % 16 == 0 {
                noise.tune(150.0 * m * (10_000.0f64 / 150.0).powf(u.powf(1.2)));
            }
            let p = 2.0 * PI * osc.step(200.0 * m * 8f64.powf(u));
            let tone = p.sin() + 0.5 * (2.0 * p).sin() + 0.33 * (3.0 * p).sin();
            let swell = 0.5 + 0.5 * (-(d - t) / 0.012).exp();
            (0.7 * noise.next(rng) + 0.25 * tone) * u * u * swell
        })
        .collect()
}

/// Pop: a sine sliding up from 400 to 1200 Hz with a fast decay.
pub(super) fn pop(n: usize, d: f64, m: f64, rng: &mut Rng) -> Vec<f64> {
    let mut osc = Osc(0.0);
    (0..n)
        .map(|i| {
            let t = i as f64 / FS;
            let tone = osc.sine(m * 400.0 * 3f64.powf(t / d));
            let click = 0.15 * rng.noise() * (-t / 0.001).exp();
            (tone + click) * (-t / (0.35 * d)).exp()
        })
        .collect()
}

/// Click: a tiny band-passed noise burst with a 2 kHz blip.
pub(super) fn click(n: usize, d: f64, m: f64, rng: &mut Rng) -> Vec<f64> {
    let mut bp = Biquad::rbj(Shape::BandPass, 3000.0 * m, 2.0, FS);
    let mut osc = Osc(0.0);
    (0..n)
        .map(|i| {
            let t = i as f64 / FS;
            let x = 2.0 * bp.run(rng.noise()) + 0.5 * osc.sine(2000.0 * m);
            x * (-t / (d / 4.0)).exp() * punch(t, 1.0)
        })
        .collect()
}

/// Tick: a short knock of noise around 3.5 kHz with a 1.8 kHz ring.
pub(super) fn tick(n: usize, m: f64, rng: &mut Rng) -> Vec<f64> {
    let mut bp = Biquad::rbj(Shape::BandPass, 3500.0 * m, 3.0, FS);
    let mut osc = Osc(0.0);
    (0..n)
        .map(|i| {
            let t = i as f64 / FS;
            2.5 * bp.run(rng.noise()) * (-t / 0.004).exp()
                + 0.6 * osc.sine(1800.0 * m) * (-t / 0.012).exp()
        })
        .collect()
}

/// Snare: high-passed noise and a 200 -> 180 Hz body.
pub(super) fn snare(n: usize, d: f64, m: f64, rng: &mut Rng) -> Vec<f64> {
    let stretch = d / 0.25;
    let mut hp = Biquad::rbj(Shape::HighPass, 1200.0 * m, 0.7, FS);
    let mut body = Osc(0.25);
    (0..n)
        .map(|i| {
            let t = i as f64 / FS;
            let noise = rng.noise();
            let tone = body.sine(m * (180.0 + 20.0 * (-t / 0.02).exp()));
            let x = 0.8 * hp.run(noise) * (-t / (0.08 * stretch)).exp()
                + 0.7 * tone * (-t / (0.05 * stretch)).exp()
                + 0.4 * noise * (-t / 0.002).exp();
            x * punch(t, 1.0)
        })
        .collect()
}

/// Flash: a bright noise burst with a quick chirp falling 4 kHz -> 300 Hz.
pub(super) fn flash(n: usize, d: f64, m: f64, rng: &mut Rng) -> Vec<f64> {
    let stretch = d / 0.35;
    let mut hp = Biquad::rbj(Shape::HighPass, 3000.0 * m, 0.7, FS);
    let mut osc = Osc(0.0);
    (0..n)
        .map(|i| {
            let t = i as f64 / FS;
            let p = 2.0 * PI * osc.step(m * (300.0 + 3700.0 * (-t / 0.04).exp()));
            let chirp = p.sin() + 0.3 * (2.0 * p).sin();
            let x = 0.9 * hp.run(rng.noise()) * (-t / (0.06 * stretch)).exp()
                + 0.5 * chirp * (-t / (0.12 * stretch)).exp();
            x * punch(t, 1.0)
        })
        .collect()
}

/// Glitch: short bursts of bit-crushed noise and buzz, some repeated
/// (stutter), some silent; the first burst is the loudest.
pub(super) fn glitch(n: usize, m: f64, rng: &mut Rng) -> Vec<f64> {
    let mut out = vec![0.0; n];
    let edge = 48;
    let mut start = 0;
    let mut last: Option<(usize, usize)> = None;
    let mut k = 0;
    while start < n {
        let secs = if k == 0 { 0.02 } else { rng.range(0.008, 0.03) };
        let len = ((secs * FS) as usize).clamp(1, n - start);
        let amp = if k == 0 { 1.0 } else { rng.range(0.3, 0.65) };
        let what = if k == 0 { 0 } else { rng.next_u64() % 4 };
        let env = |j: usize| {
            let from_edge = j.min(len - 1 - j);
            let ramp = (from_edge as f64 / edge as f64).min(1.0);
            amp * ramp * (-(j as f64) / FS / 0.012).exp()
        };
        let (head, tail) = out.split_at_mut(start);
        let burst = &mut tail[..len];
        match (what, last) {
            (0, _) => {
                let hold = (FS / (rng.range(1500.0, 6000.0) * m)).max(1.0) as usize;
                let steps = 2f64.powi(2 + (rng.next_u64() % 3) as i32);
                let mut v = 0.0;
                for (j, s) in burst.iter_mut().enumerate() {
                    if j % hold == 0 {
                        v = (rng.noise() * steps).round() / steps;
                    }
                    *s = v * env(j);
                }
            }
            (1, _) => {
                let mut osc = Osc(0.0);
                let f = rng.range(80.0, 800.0) * m;
                for (j, s) in burst.iter_mut().enumerate() {
                    *s = 0.55 * osc.sine(f).signum() * env(j);
                }
            }
            (2, Some((from, l))) => {
                let l = l.min(len);
                for (s, v) in burst[..l].iter_mut().zip(&head[from..from + l]) {
                    *s = v * amp;
                }
            }
            _ => {}
        }
        if what < 2 {
            last = Some((start, len));
        }
        start += len;
        k += 1;
    }
    out
}

/// Kick: a sine dropping from about 150 Hz to 48 Hz, with a click.
pub(super) fn kick(n: usize, m: f64, rng: &mut Rng) -> Vec<f64> {
    let mut osc = Osc(0.0);
    let mut lp = Biquad::rbj(Shape::LowPass, 3000.0, 0.7, FS);
    (0..n)
        .map(|i| {
            let t = i as f64 / FS;
            let body = osc.sine(m * (48.0 + 100.0 * (-t / 0.03).exp()));
            let click = lp.run(rng.noise()) * (-t / 0.002).exp();
            (1.4 * body).tanh() * (-t / 0.12).exp() + 0.25 * click
        })
        .collect()
}

/// Clap: three quick slaps of band-passed noise, the last one ringing out.
pub(super) fn clap(n: usize, m: f64, rng: &mut Rng) -> Vec<f64> {
    let mut bp = Biquad::rbj(Shape::BandPass, 1300.0 * m, 1.2, FS);
    (0..n)
        .map(|i| {
            let t = i as f64 / FS;
            let env = if t < 0.02 {
                (-(t % 0.01) / 0.003).exp()
            } else {
                (-(t - 0.02) / 0.06).exp()
            };
            bp.run(rng.noise()) * env
        })
        .collect()
}

/// Hi-hat: noise above 7 kHz with a `decay` second fade.
pub(super) fn hat(n: usize, decay: f64, m: f64, rng: &mut Rng) -> Vec<f64> {
    let mut hp = [Biquad::rbj(Shape::HighPass, 7000.0 * m, 0.7, FS); 2];
    (0..n)
        .map(|i| {
            let [a, b] = &mut hp;
            b.run(a.run(rng.noise())) * (-(i as f64 / FS) / decay).exp()
        })
        .collect()
}

/// Crash cymbal: bright noise with a long fade.
pub(super) fn crash(n: usize, m: f64, rng: &mut Rng) -> Vec<f64> {
    let mut hp = Biquad::rbj(Shape::HighPass, 4000.0 * m, 0.7, FS);
    let mut bp = Biquad::rbj(Shape::BandPass, 6500.0 * m, 0.8, FS);
    (0..n)
        .map(|i| {
            let x = rng.noise();
            (hp.run(x) + 0.6 * bp.run(x)) * (-(i as f64 / FS) / 0.5).exp()
        })
        .collect()
}

/// Band-limited sawtooth (PolyBLEP); the phase is in turns.
pub(super) struct Saw(pub(super) f64);

impl Saw {
    pub(super) fn next(&mut self, freq: f64) -> f64 {
        let dt = freq / FS;
        let p = self.0;
        self.0 = (p + dt).fract();
        let blep = if p < dt {
            let x = p / dt;
            2.0 * x - x * x - 1.0
        } else if p > 1.0 - dt {
            let x = (p - 1.0) / dt;
            x * x + 2.0 * x + 1.0
        } else {
            0.0
        };
        2.0 * p - 1.0 - blep
    }
}
