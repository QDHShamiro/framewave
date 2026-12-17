//! Export mastering: one static gain to the target loudness, then a
//! look-ahead true-peak limiter that keeps the peaks under the ceiling.

use std::collections::VecDeque;
use std::ops::RangeInclusive;
use std::path::Path;

use anyhow::Result;
use fw_core::Settings;
use fw_core::validate::{LOUDNESS_RANGE, TRUE_PEAK_RANGE};
use serde::Serialize;

use crate::loudness::{Analyzer, Measurement, PeakWindow, TAPS, Upsampler, measure_file};

/// Loudness target of an export.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Master {
    /// Integrated loudness in LUFS, e.g. -14.
    pub lufs: f64,
    /// True-peak ceiling in dBTP, e.g. -1.5.
    pub true_peak: f64,
}

impl Master {
    /// The project's loudness target, `None` when mastering is off (unset
    /// or 0). Values `set_settings` would refuse, NaN too, are held to its
    /// ranges, so the ceiling never goes over 0 dBTP; `validate` reports
    /// them and export refuses them before this.
    pub fn from_settings(s: &Settings) -> Option<Master> {
        // `max` and `min` give the bound when `v` is NaN.
        let hold = |v: f64, r: RangeInclusive<f64>| v.max(*r.start()).min(*r.end());
        let lufs = s.loudness.filter(|l| *l != 0.0)?;
        Some(Master {
            lufs: hold(lufs, LOUDNESS_RANGE),
            true_peak: hold(s.true_peak, TRUE_PEAK_RANGE),
        })
    }
}

/// What the mastering did, for the export report.
#[derive(Debug, Clone, Serialize)]
pub struct MasterReport {
    pub target_lufs: f64,
    pub true_peak_limit: f64,
    /// The mix before mastering.
    pub input: Measurement,
    /// Static gain in dB.
    pub gain_db: f64,
    /// The mastered mix as it goes to the encoder; it can sit a little off
    /// the target to make up for what the encoder changes.
    pub output: Measurement,
    /// The encoded file as players decode it.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub encoded: Option<Measurement>,
}

/// Takes mixed stereo blocks.
pub type Sink<'a> = dyn FnMut(&[f32]) -> Result<()> + 'a;
/// Feeds the whole mix to a sink, from its start, each time it is called.
pub type Pass<'a> = dyn FnMut(&mut Sink) -> Result<()> + 'a;

/// Most the mastering turns a mix up or down, in dB.
const MAX_BOOST: f64 = 30.0;
const MAX_CUT: f64 = 40.0;
/// Limiter look-ahead and release in seconds.
const LOOKAHEAD: f64 = 0.005;
const RELEASE: f64 = 0.05;
/// Extra passes to make up for loudness the limiter takes off.
const MAKEUP_PASSES: usize = 4;

/// The gain an export gets, found by measuring the mix first.
#[derive(Debug, Clone)]
pub struct Plan {
    pub master: Master,
    pub input: Measurement,
    pub gain_db: f64,
}

/// Measures the mix and finds the gain that brings it to `m.lufs` with the
/// limiter holding the true peak. Mixes that need limiting take a few more
/// passes, because limiting lowers the loudness a little.
pub fn plan(m: Master, rate: u32, pass: &mut Pass) -> Result<Plan> {
    let mut a = Analyzer::new(rate);
    pass(&mut |b| {
        a.push(b);
        Ok(())
    })?;
    let input = a.finish();
    let Some(lufs) = input.lufs else {
        return Ok(Plan {
            master: m,
            input,
            gain_db: 0.0,
        });
    };
    let mut gain = (m.lufs - lufs).clamp(-MAX_CUT, MAX_BOOST);
    if input.true_peak.is_some_and(|tp| tp + gain > m.true_peak) {
        let mut last: Option<(f64, f64)> = None;
        for _ in 0..MAKEUP_PASSES {
            let mut chain = Chain::new(rate, gain, m.true_peak);
            pass(&mut |b| chain.push(b, &mut |_| Ok(())))?;
            let Some(got) = chain.finish(&mut |_| Ok(()))?.lufs else {
                break;
            };
            let miss = m.lufs - got;
            if miss.abs() < 0.05 {
                break;
            }
            // Limiting flattens the curve: one dB of gain adds less than a
            // dB of loudness. Step by the slope seen so far.
            let slope = match last {
                Some((g, l)) if (gain - g).abs() > 0.01 => ((got - l) / (gain - g)).clamp(0.1, 1.0),
                _ => 1.0,
            };
            last = Some((gain, got));
            gain = (gain + miss / slope).clamp(-MAX_CUT, MAX_BOOST);
        }
    }
    Ok(Plan {
        master: m,
        input,
        gain_db: gain,
    })
}

impl Plan {
    /// Streams the mastered mix to `out` (as many frames as the input) and
    /// measures what it sent.
    pub fn run(&self, rate: u32, pass: &mut Pass, out: &mut Sink) -> Result<MasterReport> {
        let mut chain = Chain::new(rate, self.gain_db, self.master.true_peak);
        pass(&mut |b| chain.push(b, out))?;
        let output = chain.finish(out)?;
        Ok(MasterReport {
            target_lufs: self.master.lufs,
            true_peak_limit: self.master.true_peak,
            input: self.input.rounded(),
            gain_db: (self.gain_db * 100.0).round() / 100.0,
            output: output.rounded(),
            encoded: None,
        })
    }
}

/// Gain, limiter and meter: the export's master chain.
struct Chain {
    gain: f64,
    limiter: Limiter,
    meter: Analyzer,
    buf: Vec<f32>,
}

impl Chain {
    fn new(rate: u32, gain_db: f64, ceiling_db: f64) -> Chain {
        Chain {
            gain: 10f64.powf(gain_db / 20.0),
            limiter: Limiter::new(rate, ceiling_db),
            meter: Analyzer::new(rate),
            buf: Vec::new(),
        }
    }

    fn push(&mut self, block: &[f32], out: &mut Sink) -> Result<()> {
        self.buf.clear();
        for f in block.as_chunks::<2>().0 {
            let frame = [f[0] as f64 * self.gain, f[1] as f64 * self.gain];
            self.limiter.push(frame, &mut self.buf);
        }
        self.emit(out)
    }

    fn emit(&mut self, out: &mut Sink) -> Result<()> {
        if self.buf.is_empty() {
            return Ok(());
        }
        self.meter.push(&self.buf);
        out(&self.buf)
    }

    fn finish(mut self, out: &mut Sink) -> Result<Measurement> {
        self.buf.clear();
        self.limiter.finish(&mut self.buf);
        self.emit(out)?;
        Ok(self.meter.finish())
    }
}

/// Look-ahead true-peak limiter, stereo linked. The gain is already down
/// when a peak arrives (5 ms ramp) and comes back with a 50 ms release.
/// The output is the input delayed by the look-ahead; `finish` flushes it.
struct Limiter {
    ceiling: f64,
    look: usize,
    release: f64,
    up: Upsampler,
    win: [PeakWindow; 2],
    fed: u64,
    sent: u64,
    last_peak: f64,
    audio: VecDeque<[f64; 2]>,
    /// Sliding minimum of the needed gains: (frame, gain).
    mins: VecDeque<(u64, f64)>,
    smooth: f64,
    ramp: VecDeque<f64>,
    ramp_sum: f64,
}

impl Limiter {
    fn new(rate: u32, ceiling_db: f64) -> Limiter {
        let rate = rate as f64;
        Limiter {
            ceiling: 10f64.powf(ceiling_db / 20.0),
            look: ((LOOKAHEAD * rate).round() as usize).max(1),
            release: (-1.0 / (RELEASE * rate)).exp(),
            up: Upsampler::new(),
            win: [PeakWindow::default(), PeakWindow::default()],
            fed: 0,
            sent: 0,
            last_peak: 0.0,
            audio: VecDeque::new(),
            mins: VecDeque::new(),
            smooth: 1.0,
            ramp: VecDeque::new(),
            ramp_sum: 0.0,
        }
    }

    /// Takes one frame; appends the frames that are ready to `out`.
    fn push(&mut self, frame: [f64; 2], out: &mut Vec<f32>) {
        self.audio.push_back(frame);
        let mut peak = 0.0f64;
        for (c, w) in self.win.iter_mut().enumerate() {
            w.push(frame[c]);
            peak = peak.max(self.up.interval_peak(w.window()));
        }
        self.fed += 1;
        // The gap just measured starts at this frame.
        let Some(n) = self.fed.checked_sub(TAPS as u64 / 2 + 1) else {
            self.last_peak = peak;
            return;
        };
        // A frame touches the gaps on both of its sides.
        let need = (self.ceiling / peak.max(self.last_peak).max(1e-12)).min(1.0);
        self.last_peak = peak;
        while self.mins.back().is_some_and(|&(_, g)| g >= need) {
            self.mins.pop_back();
        }
        self.mins.push_back((n, need));
        let look = self.look as u64;
        while self.mins.front().is_some_and(|&(k, _)| k + look < n) {
            self.mins.pop_front();
        }
        let min = self.mins.front().map_or(1.0, |&(_, g)| g);
        self.smooth = if min <= self.smooth {
            min
        } else {
            min + (self.smooth - min) * self.release
        };
        self.ramp.push_back(self.smooth);
        self.ramp_sum += self.smooth;
        if self.ramp.len() > self.look + 1
            && let Some(old) = self.ramp.pop_front()
        {
            self.ramp_sum -= old;
        }
        // The ramp ends on the frame `look` back: its gain is already down
        // to what every peak within the look-ahead needs.
        if n >= look
            && let Some([l, r]) = self.audio.pop_front()
        {
            let g = (self.ramp_sum / (self.look + 1) as f64).min(1.0);
            out.extend([(l * g) as f32, (r * g) as f32]);
            self.sent += 1;
        }
    }

    /// Sends the frames still held back (as many as came in).
    fn finish(&mut self, out: &mut Vec<f32>) {
        let real = self.fed;
        while self.sent < real {
            self.push([0.0; 2], out);
        }
    }
}

/// How far an encoded file may go over the true-peak ceiling, in dB.
const CODEC_SLACK: f64 = 0.1;
/// How far an encoded file's loudness may miss the target, in LU.
const LOUDNESS_SLACK: f64 = 0.2;
/// Most times one export encodes its audio to land on the target.
const ENCODES: usize = 3;

/// Encodes the mix, mastered to the given target, into the given file.
pub type Encode<'a> = dyn FnMut(Master, &Path) -> Result<MasterReport> + 'a;

/// Lands `out`, encoded as `first` reports, on that report's target. Lossy
/// encoders push the peaks up and take a little loudness away, so the file
/// is measured; while it misses, the mix is encoded again (at most
/// `ENCODES` times in all) with the target moved by what the encoder
/// changed, and each try that comes closer takes the place of `out`.
pub fn land(first: MasterReport, out: &Path, encode: &mut Encode) -> Result<MasterReport> {
    let name = out.file_name().unwrap_or_default().to_string_lossy();
    let retry = out.with_file_name(format!("retry-{name}"));
    let landed = retry_until_met(first, out, &retry, encode);
    let _ = std::fs::remove_file(&retry);
    landed
}

fn retry_until_met(
    mut best: MasterReport,
    out: &Path,
    retry: &Path,
    encode: &mut Encode,
) -> Result<MasterReport> {
    let asked = Master {
        lufs: best.target_lufs,
        true_peak: best.true_peak_limit,
    };
    let (mut used, mut file) = (asked, measure_file(out)?);
    for _ in 1..ENCODES {
        let Some(next) = retarget(asked, used, &best.output, &file) else {
            break;
        };
        let report = encode(next, retry)?;
        let tried = measure_file(retry)?;
        if miss(asked, &tried) >= miss(asked, &file) {
            break;
        }
        std::fs::rename(retry, out)?;
        (best, used, file) = (report, next, tried);
    }
    best.target_lufs = asked.lufs;
    best.true_peak_limit = asked.true_peak;
    best.encoded = Some(file.rounded());
    Ok(best)
}

/// How far a file misses `asked`, past the slack: a dB over the ceiling
/// counts ten times a LU off the loudness. 0 when it meets it.
fn miss(asked: Master, file: &Measurement) -> f64 {
    let over = file
        .true_peak
        .map_or(0.0, |tp| tp - asked.true_peak - CODEC_SLACK);
    let off = file
        .lufs
        .map_or(0.0, |l| (l - asked.lufs).abs() - LOUDNESS_SLACK);
    10.0 * over.max(0.0) + off.max(0.0)
}

/// The target for the next encode, after one mastered to `used` sent `sent`
/// to the encoder and the file came out as `file`. Peaks first: a file over
/// the ceiling gets the limiter lower by what the encoder added, one under
/// it the loudness the encoder took away. `None` when the file meets
/// `asked` or nothing would move.
fn retarget(asked: Master, used: Master, sent: &Measurement, file: &Measurement) -> Option<Master> {
    let mut next = used;
    if let (Some(f), Some(s)) = (file.true_peak, sent.true_peak)
        && f > asked.true_peak + CODEC_SLACK
    {
        next.true_peak = asked.true_peak - (f - s) - CODEC_SLACK;
    } else if let (Some(f), Some(s)) = (file.lufs, sent.lufs)
        && (f - asked.lufs).abs() > LOUDNESS_SLACK
    {
        next.lufs = asked.lufs - (f - s);
    }
    let moved = |a: f64, b: f64| (a - b).abs() > 0.05;
    (moved(next.lufs, used.lufs) || moved(next.true_peak, used.true_peak)).then_some(next)
}

#[cfg(test)]
mod tests;
