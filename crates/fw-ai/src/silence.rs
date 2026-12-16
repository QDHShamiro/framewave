//! Finds pauses in speech so they can be cut out ("jump cuts").

use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
pub struct SilenceOptions {
    /// Level below which audio counts as silent, in dBFS. `None` = measure
    /// the noise floor of the recording and pick a level above it.
    #[serde(default)]
    pub threshold_db: Option<f64>,
    /// Only cut pauses at least this long (seconds).
    #[serde(default = "min_silence")]
    pub min_silence: f64,
    /// Keep this much of the pause on each side so words are not clipped.
    #[serde(default = "pad")]
    pub pad: f64,
}

fn min_silence() -> f64 {
    0.45
}
fn pad() -> f64 {
    0.12
}

impl Default for SilenceOptions {
    fn default() -> Self {
        SilenceOptions {
            threshold_db: None,
            min_silence: min_silence(),
            pad: pad(),
        }
    }
}

#[derive(Debug, Clone, Serialize, JsonSchema)]
pub struct SilenceReport {
    pub threshold_db: f64,
    /// Ranges to remove, in seconds.
    pub ranges: Vec<(f64, f64)>,
    pub removed: f64,
}

const WIN: f64 = 0.02;

fn levels(samples: &[f32], rate: u32) -> Vec<f64> {
    let n = ((rate as f64 * WIN) as usize).max(1);
    samples
        .chunks(n)
        .map(|c| {
            let e = c.iter().map(|s| (*s as f64).powi(2)).sum::<f64>() / c.len() as f64;
            10.0 * (e + 1e-12).log10()
        })
        .collect()
}

/// Picks a threshold between the noise floor and the speech level.
pub fn auto_threshold(db: &[f64]) -> f64 {
    if db.is_empty() {
        return -40.0;
    }
    // Digital silence is -120 dB; treat it as a -90 dB floor.
    let mut v: Vec<f64> = db.iter().map(|d| d.max(-90.0)).collect();
    v.sort_by(f64::total_cmp);
    let floor = v[v.len() / 10];
    let speech = v[v.len() * 9 / 10];
    if speech - floor < 12.0 {
        // No clear pauses: stay below the speech level.
        return (speech - 12.0).clamp(-60.0, -20.0);
    }
    // A third of the way from the floor to the speech level.
    (floor + (speech - floor) / 3.0).clamp(-60.0, -20.0)
}

pub fn detect(samples: &[f32], rate: u32, o: &SilenceOptions) -> SilenceReport {
    let db = levels(samples, rate);
    let threshold = o.threshold_db.unwrap_or_else(|| auto_threshold(&db));
    let total = samples.len() as f64 / rate as f64;
    let mut ranges = Vec::new();
    let mut i = 0;
    while i < db.len() {
        if db[i] >= threshold {
            i += 1;
            continue;
        }
        let j = (i..db.len())
            .find(|&k| db[k] >= threshold)
            .unwrap_or(db.len());
        let (a, b) = (i as f64 * WIN, (j as f64 * WIN).min(total));
        if b - a >= o.min_silence {
            let from = if i == 0 { 0.0 } else { a + o.pad };
            let to = if j == db.len() { total } else { b - o.pad };
            if to - from > 0.05 {
                ranges.push((crate::round(from), crate::round(to)));
            }
        }
        i = j;
    }
    let removed = ranges.iter().map(|(a, b)| b - a).sum();
    SilenceReport {
        threshold_db: (threshold * 10.0).round() / 10.0,
        ranges,
        removed,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn speechy(rate: u32) -> Vec<f32> {
        // 1 s tone, 1 s near-silence, 0.5 s tone, 0.2 s gap, 1 s tone.
        let mut v = Vec::new();
        let mut push = |secs: f64, amp: f32| {
            for k in 0..(secs * rate as f64) as usize {
                v.push(amp * (k as f32 * 0.07).sin());
            }
        };
        push(1.0, 0.5);
        push(1.0, 0.001);
        push(0.5, 0.5);
        push(0.2, 0.001);
        push(1.0, 0.5);
        v
    }

    #[test]
    fn finds_long_pause_only() {
        let r = detect(&speechy(16_000), 16_000, &SilenceOptions::default());
        assert_eq!(r.ranges.len(), 1, "{:?}", r);
        let (a, b) = r.ranges[0];
        assert!(
            (a - 1.12).abs() < 0.03 && (b - 1.88).abs() < 0.03,
            "{a} {b}"
        );
        assert!(r.threshold_db < -20.0 && r.threshold_db > -60.0);
    }

    #[test]
    fn leading_silence_is_cut_to_zero() {
        let mut s = vec![0.0f32; 16_000];
        s.extend(speechy(16_000));
        let r = detect(&s, 16_000, &SilenceOptions::default());
        assert_eq!(r.ranges[0].0, 0.0);
        assert!((r.ranges[0].1 - 0.88).abs() < 0.03);
    }
}
