//! Calm, build, drop and outro parts of a song, cut at bar starts.

use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

use super::{Beats, Curves, DROP_DB, beat_len, level};

/// Builds and outros are at most this many bars long.
const MAX_BARS: usize = 8;

/// What a part of the song does.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "lowercase")]
pub enum SectionKind {
    /// Intro, verse, breakdown: nothing special.
    Calm,
    /// Bars right before a drop that keep rising (risers, snare rolls).
    Build,
    /// From a drop until the bass falls away.
    Drop,
    /// Quiet bars at the end.
    Outro,
}

impl SectionKind {
    /// Lowercase name, as in JSON.
    pub fn name(self) -> &'static str {
        match self {
            SectionKind::Calm => "calm",
            SectionKind::Build => "build",
            SectionKind::Drop => "drop",
            SectionKind::Outro => "outro",
        }
    }
}

/// One part of the song, from `from` up to `to` (seconds).
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct Section {
    pub kind: SectionKind,
    pub from: f64,
    pub to: f64,
}

/// A bar of the song (or the part of one before or after a drop).
struct Piece {
    from: f64,
    to: f64,
    /// Starts on a drop.
    drop: bool,
    bass: f64,
    loud: f64,
    high: f64,
    /// Onsets per second.
    hits: f64,
}

/// The song from the first beat to `end`, cut at bar starts and drops. A
/// tail of under a beat after the last bar start joins that bar.
fn pieces(c: &Curves, b: &Beats, end: f64) -> Vec<Piece> {
    let Some(&first) = b.beats.first().filter(|f| **f < end) else {
        return vec![];
    };
    let mut cuts: Vec<f64> = b
        .downbeats
        .iter()
        .chain(&b.drops)
        .copied()
        .filter(|t| *t > first && *t < end)
        .collect();
    cuts.push(first);
    cuts.sort_by(f64::total_cmp);
    cuts.dedup();
    if let [_, .., last] = cuts[..]
        && end - last < 0.9 * beat_len(&b.beats)
        && !b.drops.contains(&last)
    {
        cuts.pop();
    }
    let ends: Vec<f64> = cuts.iter().skip(1).copied().chain([end]).collect();
    cuts.iter()
        .zip(ends)
        .map(|(&from, to)| Piece {
            from,
            to,
            drop: b.drops.contains(&from),
            bass: level(&c.bass, from, to),
            loud: level(&c.power, from, to),
            high: level(&c.high, from, to),
            hits: b.onsets.iter().filter(|t| (from..to).contains(*t)).count() as f64 / (to - from),
        })
        .collect()
}

/// Splits the song from the first beat to `end` into sections. Boundaries
/// sit on bar starts; a drop section starts on its drop beat.
pub(super) fn split(c: &Curves, b: &Beats, end: f64) -> Vec<Section> {
    let p = pieces(c, b, end);
    let beat = beat_len(&b.beats);
    let mut kind = vec![SectionKind::Calm; p.len()];
    mark_outro(&mut kind, &p, beat);
    let drops: Vec<usize> = (0..p.len()).filter(|&i| p[i].drop).collect();
    for &d in &drops {
        mark_build(&mut kind, &p, d);
    }
    for &d in &drops {
        let top = level(&c.bass, p[d].from, p[d].from + 4.0 * beat);
        mark_drop(&mut kind, &p, d, top);
    }
    merge(&p, &kind)
}

/// Quiet pieces at the end: at most 8, each 6 dB or more under the
/// loudest piece. None when the song ends loud.
fn mark_outro(kind: &mut [SectionKind], p: &[Piece], beat: f64) {
    let top = p
        .iter()
        .filter(|x| x.to - x.from >= 0.9 * beat)
        .map(|x| x.loud)
        .fold(f64::NEG_INFINITY, f64::max);
    for i in (0..p.len()).rev().take(MAX_BARS) {
        if p[i].drop || p[i].loud > top - DROP_DB {
            break;
        }
        kind[i] = SectionKind::Outro;
    }
}

/// Pieces right before drop piece `d` that keep rising: at most 8, and
/// never over a piece that is labelled or starts a drop. The piece right
/// before the drop may be a break (a pause, a held note): it joins the
/// build when the pieces before it rise.
fn mark_build(kind: &mut [SectionKind], p: &[Piece], d: usize) {
    let mut i = d;
    if !rises(kind, p, d) && d >= 1 && free(kind, p, d - 1) && rises(kind, p, d - 1) {
        i -= 1;
        kind[i] = SectionKind::Build;
    }
    while d - i < MAX_BARS && rises(kind, p, i) {
        i -= 1;
        kind[i] = SectionKind::Build;
    }
}

/// True when piece `i` is calm and does not start a drop.
fn free(kind: &[SectionKind], p: &[Piece], i: usize) -> bool {
    kind[i] == SectionKind::Calm && !p[i].drop
}

/// True when the piece before piece `i` is free and rises over the one
/// before it.
fn rises(kind: &[SectionKind], p: &[Piece], i: usize) -> bool {
    i >= 2 && free(kind, p, i - 1) && rising(&p[i - 2], &p[i - 1])
}

/// True when `cur` is louder, brighter or busier than `prev`.
fn rising(prev: &Piece, cur: &Piece) -> bool {
    cur.loud >= prev.loud + 1.0 || cur.high >= prev.high + 1.0 || cur.hits > prev.hits * 1.25 + 0.5
}

/// Drop piece `d` and the pieces after it, until the bass stays 6 dB under
/// `top` (the drop's first bar) for two pieces, a piece is labelled
/// already or the next drop starts.
fn mark_drop(kind: &mut [SectionKind], p: &[Piece], d: usize, top: f64) {
    kind[d] = SectionKind::Drop;
    for i in d + 1..p.len() {
        let quiet = p[i..(i + 2).min(p.len())]
            .iter()
            .all(|x| x.bass <= top - DROP_DB);
        if p[i].drop || kind[i] != SectionKind::Calm || quiet {
            break;
        }
        kind[i] = SectionKind::Drop;
    }
}

/// Joins neighbouring pieces of the same kind; each drop starts its own
/// section.
fn merge(p: &[Piece], kind: &[SectionKind]) -> Vec<Section> {
    let mut out: Vec<Section> = Vec::new();
    for (x, &k) in p.iter().zip(kind) {
        match out.last_mut() {
            Some(s) if s.kind == k && !x.drop => s.to = x.to,
            _ => out.push(Section {
                kind: k,
                from: x.from,
                to: x.to,
            }),
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::super::{HOP, N, RATE};
    use super::SectionKind::*;
    use super::*;

    /// 120 BPM from 0 s until `end` (bars of 2 s), a drop at `drop`, and
    /// curves that follow `level(t)` (power at time t).
    fn song(end: f64, drop: Option<f64>, level: impl Fn(f64) -> f64) -> (Curves, Beats) {
        let hops = ((end * RATE as f64 - N as f64) / HOP as f64) as usize + 1;
        let at = |i: usize| level((i * HOP + N / 2) as f64 / RATE as f64);
        let v: Vec<f64> = (0..hops).map(at).collect();
        let c = Curves {
            on: vec![0.0; hops],
            power: v.clone(),
            bass: v.clone(),
            high: v,
        };
        let beats: Vec<f64> = (0..)
            .map(|i| i as f64 * 0.5)
            .take_while(|t| *t < end)
            .collect();
        let b = Beats {
            bpm: 120.0,
            downbeats: beats.iter().copied().step_by(4).collect(),
            beats,
            drops: drop.into_iter().collect(),
            ..Beats::default()
        };
        (c, b)
    }

    fn kinds(s: &[Section]) -> Vec<(SectionKind, f64, f64)> {
        s.iter().map(|x| (x.kind, x.from, x.to)).collect()
    }

    #[test]
    fn a_short_tail_joins_the_last_bar() {
        // The file ends 30 ms after the last bar start: no hop fits in
        // there, which must not read as a quiet outro.
        let (c, b) = song(18.03, None, |_| 1.0);
        assert_eq!(b.downbeats.last(), Some(&18.0));
        assert_eq!(kinds(&split(&c, &b, 18.03)), [(Calm, 0.0, 18.03)]);
        // A whole bar after the last start still is its own piece.
        let (c, b) = song(20.0, None, |t| if t < 18.0 { 1.0 } else { 0.01 });
        let want = [(Calm, 0.0, 18.0), (Outro, 18.0, 20.0)];
        assert_eq!(kinds(&split(&c, &b, 20.0)), want);
    }

    #[test]
    fn a_break_before_the_drop_stays_in_the_build() {
        // Bars 4-6 rise 3 dB each, bar 7 (or its second half) is a pause,
        // the drop comes at bar 8.
        for pause in [14.0, 15.0] {
            let level = |t: f64| match t {
                t if t < 8.0 => 0.01,
                t if t < pause => 0.01 * 2f64.powi((t / 2.0) as i32 - 3),
                t if t < 16.0 => 1e-4,
                _ => 1.0,
            };
            let (c, b) = song(32.0, Some(16.0), level);
            let want = [(Calm, 0.0, 8.0), (Build, 8.0, 16.0), (Drop, 16.0, 32.0)];
            assert_eq!(kinds(&split(&c, &b, 32.0)), want, "pause from {pause}");
        }
        // Without a rise before it, a pause stays calm.
        let (c, b) = song(32.0, Some(16.0), |t| match t {
            t if (14.0..16.0).contains(&t) => 1e-4,
            t if t < 16.0 => 0.01,
            _ => 1.0,
        });
        let want = [(Calm, 0.0, 16.0), (Drop, 16.0, 32.0)];
        assert_eq!(kinds(&split(&c, &b, 32.0)), want);
    }
}
