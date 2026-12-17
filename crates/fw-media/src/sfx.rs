//! Sound effects and a demo song, made from code: no samples, no downloads.
//! The same parameters always give the same sound (own random numbers).
//! Every sound is 48 kHz stereo, fades in and out over a few milliseconds so
//! it never clicks, and is scaled so its loudest sample sits at its gain.

use std::f64::consts::{PI, SQRT_2};
use std::fmt;
use std::path::Path;

use anyhow::{Context, Result, bail};

use crate::dsp::Rng;
use synth::*;

mod song;
mod synth;

pub use song::Song;

/// Sample rate of every sound.
pub const RATE: u32 = 48_000;
/// Goes up whenever a sound changes, so cached files get made again.
pub const VERSION: u32 = 1;

const FS: f64 = RATE as f64;

/// The sounds `framewave sfx` can make.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Kind {
    Whoosh,
    Swish,
    Hit,
    Boom,
    Riser,
    Pop,
    Click,
    Glitch,
    Tick,
    Snare,
    Flash,
    Beat,
}

/// Defaults and limits of one kind.
struct Info {
    name: &'static str,
    about: &'static str,
    /// Default, shortest and longest length in seconds.
    dur: [f64; 3],
    /// Default peak level in dBFS.
    gain: f64,
}

/// Name, description, length (default, shortest, longest) and default
/// peak level of each kind, in the order of [`Kind::ALL`].
const INFO: [Info; 12] = [
    Info {
        name: "whoosh",
        about: "air rushing past: noise sweeping from 400 Hz up to 3-5 kHz and down; hits at its loudest point; --pan lr or rl sweeps it across",
        dur: [0.6, 0.15, 3.0],
        gain: -6.0,
    },
    Info {
        name: "swish",
        about: "a short, bright whoosh for quick moves and swipes",
        dur: [0.22, 0.08, 0.6],
        gain: -8.0,
    },
    Info {
        name: "hit",
        about: "impact: a transient, a triangle tone falling 220 to 55 Hz and a sub falling 60 to 30 Hz",
        dur: [0.6, 0.1, 3.0],
        gain: -3.0,
    },
    Info {
        name: "boom",
        about: "deep sub boom settling at 40-55 Hz",
        dur: [1.1, 0.2, 5.0],
        gain: -3.0,
    },
    Info {
        name: "riser",
        about: "noise and a tone rising for --dur seconds; it peaks at its end, so the end lands on the cue",
        dur: [2.0, 0.25, 30.0],
        gain: -8.0,
    },
    Info {
        name: "pop",
        about: "bubbly pop: a sine sliding from 400 to 1200 Hz",
        dur: [0.04, 0.01, 0.2],
        gain: -8.0,
    },
    Info {
        name: "click",
        about: "tiny UI click",
        dur: [0.008, 0.003, 0.05],
        gain: -12.0,
    },
    Info {
        name: "glitch",
        about: "stuttering, bit-crushed noise bursts",
        dur: [0.25, 0.05, 2.0],
        gain: -8.0,
    },
    Info {
        name: "tick",
        about: "clock or typing tick",
        dur: [0.04, 0.01, 0.2],
        gain: -14.0,
    },
    Info {
        name: "snare",
        about: "snare drum: noise and a 180-200 Hz body",
        dur: [0.25, 0.05, 1.5],
        gain: -6.0,
    },
    Info {
        name: "flash",
        about: "camera-flash zap: a bright noise burst and a falling chirp",
        dur: [0.35, 0.1, 2.0],
        gain: -8.0,
    },
    Info {
        name: "beat",
        about: "demo song (--bpm 124 --bars 24 --drop 9): calm intro, 4-bar build with a snare roll and a riser, four-on-the-floor drop with sub bass, fading outro; its hit is the drop",
        dur: [0.0; 3],
        gain: -1.0,
    },
];

impl Kind {
    pub const ALL: [Kind; 12] = [
        Kind::Whoosh,
        Kind::Swish,
        Kind::Hit,
        Kind::Boom,
        Kind::Riser,
        Kind::Pop,
        Kind::Click,
        Kind::Glitch,
        Kind::Tick,
        Kind::Snare,
        Kind::Flash,
        Kind::Beat,
    ];

    fn info(self) -> &'static Info {
        &INFO[self as usize]
    }

    pub fn name(self) -> &'static str {
        self.info().name
    }

    /// One line on what it sounds like.
    pub fn about(self) -> &'static str {
        self.info().about
    }

    /// Default length in seconds (the song's comes from its tempo and bars).
    pub fn default_dur(self) -> f64 {
        match self {
            Kind::Beat => Song::DEFAULT.duration(),
            k => k.info().dur[0],
        }
    }

    /// Shortest and longest `--dur`; `None` for the song.
    pub fn dur_range(self) -> Option<(f64, f64)> {
        let [_, lo, hi] = self.info().dur;
        (self != Kind::Beat).then_some((lo, hi))
    }

    /// Default peak level in dBFS.
    pub fn default_gain(self) -> f64 {
        self.info().gain
    }

    pub fn parse(s: &str) -> Result<Kind> {
        let s = s.trim().to_ascii_lowercase();
        match Kind::ALL.into_iter().find(|k| k.name() == s) {
            Some(k) => Ok(k),
            None => bail!(
                "unknown sound '{s}': use one of {} (framewave sfx --list describes them)",
                Kind::ALL.map(Kind::name).join(", ")
            ),
        }
    }
}

/// Where a sound sits left to right.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Pan {
    /// Fixed, from -1 (left) to 1 (right).
    At(f64),
    /// Moves from left to right, crossing the centre on the hit.
    LeftToRight,
    RightToLeft,
}

impl Pan {
    pub fn parse(s: &str) -> Result<Pan> {
        match s.trim().to_ascii_lowercase().as_str() {
            "lr" => Ok(Pan::LeftToRight),
            "rl" => Ok(Pan::RightToLeft),
            v => match v.parse::<f64>() {
                Ok(p) if (-1.0..=1.0).contains(&p) => Ok(Pan::At(p + 0.0)),
                _ => bail!(
                    "--pan '{s}' is not valid: use a number from -1 (left) to 1 (right), lr (sweep left to right) or rl (right to left)"
                ),
            },
        }
    }

    /// Position at time `t` of a sound of length `dur` that hits at `hit`.
    fn at(self, t: f64, hit: f64, dur: f64) -> f64 {
        let sweep = || 0.9 * (4.0 * (t - hit) / dur.max(1e-3)).tanh();
        match self {
            Pan::At(p) => p,
            Pan::LeftToRight => sweep(),
            Pan::RightToLeft => -sweep(),
        }
    }
}

impl fmt::Display for Pan {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Pan::At(p) => write!(f, "{p}"),
            Pan::LeftToRight => f.write_str("lr"),
            Pan::RightToLeft => f.write_str("rl"),
        }
    }
}

/// What a sound should be like; `None` takes the kind's default.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Params {
    /// Length in seconds.
    pub dur: Option<f64>,
    /// Pitch shift in semitones.
    pub pitch: Option<f64>,
    pub seed: Option<u64>,
    pub pan: Option<Pan>,
    /// Peak level in dBFS.
    pub gain: Option<f64>,
    /// Song tempo (beat only).
    pub bpm: Option<f64>,
    /// Song length in bars (beat only).
    pub bars: Option<u32>,
    /// Bar the drop starts on, from 1 (beat only).
    pub drop: Option<u32>,
}

/// A sound with every parameter known and checked.
#[derive(Debug, Clone, PartialEq)]
pub struct Spec {
    pub kind: Kind,
    /// Length in seconds.
    pub dur: f64,
    /// Semitones.
    pub pitch: f64,
    pub seed: u64,
    pub pan: Pan,
    /// Peak level in dBFS.
    pub gain: f64,
    /// Tempo and form of the beat song.
    pub song: Option<Song>,
}

/// A rendered sound.
#[derive(Debug, Clone)]
pub struct Sound {
    /// Interleaved stereo at [`RATE`].
    pub samples: Vec<f32>,
    /// Seconds from the start to the moment that should land on the cue.
    pub hit: f64,
}

impl Sound {
    pub fn duration(&self) -> f64 {
        (self.samples.len() / 2) as f64 / FS
    }
}

fn check(v: f64, lo: f64, hi: f64, what: &str) -> Result<f64> {
    if (lo..=hi).contains(&v) {
        Ok(v)
    } else {
        bail!("{what} {v} is out of range: use {lo} to {hi}")
    }
}

impl Spec {
    /// Fills in defaults and checks every value.
    pub fn new(kind: Kind, p: &Params) -> Result<Spec> {
        // The song keeps its bass in 30-160 Hz only within half an octave.
        let range = if kind == Kind::Beat { 6.0 } else { 24.0 };
        let pitch = check(p.pitch.unwrap_or(0.0), -range, range, "--pitch (semitones)")?;
        let gain = check(
            p.gain.unwrap_or(kind.default_gain()),
            -60.0,
            0.0,
            "--gain (peak level in dB)",
        )?;
        let mut song = None;
        let dur = if let Some((lo, hi)) = kind.dur_range() {
            if p.bpm.is_some() || p.bars.is_some() || p.drop.is_some() {
                bail!(
                    "--bpm, --bars and --drop are for the beat song only, not {}",
                    kind.name()
                );
            }
            let what = format!("--dur for {}", kind.name());
            check(p.dur.unwrap_or(kind.default_dur()), lo, hi, &what)?
        } else {
            if p.dur.is_some() {
                bail!("--dur does not apply to beat: its length is --bars bars at --bpm");
            }
            let d = Song::DEFAULT;
            let s = Song {
                bpm: p.bpm.unwrap_or(d.bpm),
                bars: p.bars.unwrap_or(d.bars),
                drop: p.drop.unwrap_or(d.drop),
            };
            s.check()?;
            song = Some(s);
            s.duration()
        };
        Ok(Spec {
            kind,
            dur,
            pitch,
            seed: p.seed.unwrap_or(1),
            pan: p.pan.unwrap_or(Pan::At(0.0)),
            gain,
            song,
        })
    }

    /// Seconds from the start to the moment that should land on the cue:
    /// the loudest point of a whoosh, the end of a riser, the drop of the
    /// song, the attack of everything else.
    pub fn hit(&self) -> f64 {
        match self.kind {
            Kind::Whoosh => 0.55 * self.dur,
            Kind::Swish => 0.4 * self.dur,
            Kind::Riser => self.dur,
            Kind::Beat => self.song.map_or(0.0, |s| s.drop_time()),
            _ => fade_len(self.dur),
        }
    }

    /// Exact length of the rendered sound in seconds (whole samples).
    pub fn length(&self) -> f64 {
        (self.dur * FS).round() / FS
    }

    /// Every parameter in one line; equal lines give equal sounds.
    pub fn key(&self) -> String {
        let mut k = format!(
            "v{VERSION} {} dur={:.6} pitch={:.4} seed={} pan={} gain={:.3}",
            self.kind.name(),
            self.dur,
            self.pitch,
            self.seed,
            self.pan,
            self.gain
        );
        if let Some(s) = self.song {
            k += &format!(" bpm={:.3} bars={} drop={}", s.bpm, s.bars, s.drop);
        }
        k
    }

    /// File name from the kind and a short hash of the parameters.
    pub fn file_name(&self) -> String {
        let mut h: u64 = 0xcbf2_9ce4_8422_2325;
        for b in self.key().bytes() {
            h ^= b as u64;
            h = h.wrapping_mul(0x0100_0000_01b3);
        }
        format!("{}-{:08x}.wav", self.kind.name(), (h ^ (h >> 32)) as u32)
    }

    pub fn render(&self) -> Sound {
        let m = 2f64.powf(self.pitch / 12.0);
        let salt = (self.kind as u64 + 1).wrapping_mul(0x9E37_79B9_7F4A_7C15);
        let rng = &mut Rng::new(self.seed ^ salt);
        let n = (self.dur * FS).round() as usize;
        let (d, hit) = (self.dur, self.hit());
        let mono = match self.kind {
            Kind::Beat => {
                let song = self.song.unwrap_or(Song::DEFAULT);
                let samples = finish(song::render(&song, m, rng), self, hit);
                return Sound { samples, hit };
            }
            Kind::Whoosh => {
                let peak = rng.range(3000.0, 5000.0);
                swoosh(n, d, hit, [400.0, peak, 600.0].map(|f| f * m), rng)
            }
            Kind::Swish => {
                let peak = rng.range(4500.0, 6500.0);
                swoosh(n, d, hit, [900.0, peak, 1500.0].map(|f| f * m), rng)
            }
            Kind::Hit => impact(n, d, m, rng),
            Kind::Boom => boom(n, d, m, rng),
            Kind::Riser => riser(n, d, m, rng),
            Kind::Pop => pop(n, d, m, rng),
            Kind::Click => click(n, d, m, rng),
            Kind::Glitch => glitch(n, m, rng),
            Kind::Tick => tick(n, m, rng),
            Kind::Snare => snare(n, d, m, rng),
            Kind::Flash => flash(n, d, m, rng),
        };
        let samples = finish([mono.clone(), mono], self, hit);
        Sound { samples, hit }
    }
}

/// Fade length at each end: 3 ms, or 2 ms for very short sounds.
fn fade_len(dur: f64) -> f64 {
    if dur < 0.03 { 0.002 } else { 0.003 }
}

/// Pans, fades and scales a sound to its gain.
fn finish(mut ch: [Vec<f64>; 2], s: &Spec, hit: f64) -> Vec<f32> {
    let n = ch[0].len();
    let edge = ((fade_len(s.dur) * FS).round() as usize).clamp(1, n.max(2) / 2);
    let mut peak: f64 = 0.0;
    let [left, right] = &mut ch;
    for (i, (l, r)) in left.iter_mut().zip(right.iter_mut()).enumerate() {
        let a = (s.pan.at(i as f64 / FS, hit, s.dur) + 1.0) * PI / 4.0;
        let from_edge = i.min(n - 1 - i);
        let fade = if from_edge < edge {
            0.5 - 0.5 * (PI * from_edge as f64 / edge as f64).cos()
        } else {
            1.0
        };
        *l *= a.cos() * SQRT_2 * fade;
        *r *= a.sin() * SQRT_2 * fade;
        peak = peak.max(l.abs()).max(r.abs());
    }
    let scale = if peak > 0.0 {
        10f64.powf(s.gain / 20.0) / peak
    } else {
        0.0
    };
    (0..n)
        .flat_map(|i| [(ch[0][i] * scale) as f32, (ch[1][i] * scale) as f32])
        .collect()
}

/// 16-bit PCM WAV of interleaved stereo samples.
pub fn wav_bytes(samples: &[f32], rate: u32) -> Vec<u8> {
    let data = (samples.len() * 2) as u32;
    let mut b = Vec::with_capacity(44 + data as usize);
    b.extend_from_slice(b"RIFF");
    b.extend_from_slice(&(36 + data).to_le_bytes());
    b.extend_from_slice(b"WAVEfmt ");
    b.extend_from_slice(&16u32.to_le_bytes());
    b.extend_from_slice(&1u16.to_le_bytes()); // PCM
    b.extend_from_slice(&2u16.to_le_bytes()); // stereo
    b.extend_from_slice(&rate.to_le_bytes());
    b.extend_from_slice(&(rate * 4).to_le_bytes()); // bytes per second
    b.extend_from_slice(&4u16.to_le_bytes()); // bytes per frame
    b.extend_from_slice(&16u16.to_le_bytes()); // bits per sample
    b.extend_from_slice(b"data");
    b.extend_from_slice(&data.to_le_bytes());
    for s in samples {
        let v = (s.clamp(-1.0, 1.0) * 32767.0).round() as i16;
        b.extend_from_slice(&v.to_le_bytes());
    }
    b
}

/// Writes a stereo WAV. It goes to a temporary name first, so a half
/// written file never shows up under the real one.
pub fn write_wav(path: &Path, samples: &[f32], rate: u32) -> Result<()> {
    if let Some(dir) = path.parent().filter(|d| !d.as_os_str().is_empty()) {
        std::fs::create_dir_all(dir).with_context(|| format!("cannot create {}", dir.display()))?;
    }
    let part = path.with_extension("wav.part");
    std::fs::write(&part, wav_bytes(samples, rate))
        .with_context(|| format!("cannot write {}", part.display()))?;
    std::fs::rename(&part, path).with_context(|| format!("cannot write {}", path.display()))
}

#[cfg(test)]
pub(crate) mod tests;
