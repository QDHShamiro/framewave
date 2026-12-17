//! Picks the footage for each shot of a beat cut, so nothing is shown twice
//! while unshown footage is left.

/// A piece of footage that was shown.
struct Shown {
    src: usize,
    at: f64,
    /// Shot number when it was last shown.
    last: usize,
}

/// Hands out footage shot by shot: every piece once while any is left,
/// then the piece shown longest ago. A still is one piece.
pub(super) struct Footage<'a> {
    /// Source lengths in seconds (infinite for stills).
    lens: &'a [f64],
    /// Start of the unshown rest of each source; infinite once a still
    /// was shown.
    pos: Vec<f64>,
    /// Source to try first.
    next: usize,
    shown: Vec<Shown>,
    shots: usize,
    /// Shots that show footage shown before.
    pub(super) repeats: usize,
}

impl<'a> Footage<'a> {
    /// Footage of sources `lens` long, each video starting `skip` seconds
    /// in (or at 0 when it is not that long).
    pub(super) fn new(lens: &'a [f64], skip: f64) -> Self {
        Footage {
            lens,
            pos: lens
                .iter()
                .map(|&l| {
                    if l.is_finite() && skip < l {
                        skip.max(0.0)
                    } else {
                        0.0
                    }
                })
                .collect(),
            next: 0,
            shown: Vec::new(),
            shots: 0,
            repeats: 0,
        }
    }

    /// Source index and in point for the next shot of `len` seconds: the
    /// next source in turn with enough unshown footage, else
    /// [`Footage::reuse`].
    pub(super) fn take(&mut self, len: f64) -> (usize, f64) {
        self.shots += 1;
        let (n, from) = (self.lens.len(), self.next);
        for s in (0..n).map(|k| (from + k) % n) {
            if let Some(at) = self.unshown(s, len) {
                self.next = (s + 1) % n;
                self.pos[s] = if self.lens[s].is_finite() {
                    at + len
                } else {
                    f64::INFINITY
                };
                self.shown.push(Shown {
                    src: s,
                    at,
                    last: self.shots,
                });
                return (s, at);
            }
        }
        self.reuse(len)
    }

    /// In point of `len` seconds of unshown footage in source `s`, if it
    /// has that much left. A still is unshown until its first shot.
    fn unshown(&self, s: usize, len: f64) -> Option<f64> {
        let at = self.pos[s];
        if !at.is_finite() {
            None
        } else if self.lens[s].is_infinite() {
            Some(0.0)
        } else {
            (at + len <= self.lens[s] + 1e-9).then_some(at)
        }
    }

    /// All footage is shown: the piece shown longest ago that is long
    /// enough (stills always are), else the longest video from its start.
    fn reuse(&mut self, len: f64) -> (usize, f64) {
        let (lens, shots) = (self.lens, self.shots);
        if let Some(x) = self
            .shown
            .iter_mut()
            .filter(|x| x.at + len <= lens[x.src] + 1e-9)
            .min_by_key(|x| x.last)
        {
            x.last = shots;
            self.repeats += 1;
            return (x.src, x.at);
        }
        let s = (0..lens.len())
            .max_by(|a, b| lens[*a].total_cmp(&lens[*b]))
            .unwrap_or(0);
        if self.shown.iter().any(|x| x.src == s) {
            self.repeats += 1;
        }
        self.shown.push(Shown {
            src: s,
            at: 0.0,
            last: shots,
        });
        (s, 0.0)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn takes_turns_then_brings_back_the_oldest_piece() {
        let lens = [2.0, 3.0];
        let mut f = Footage::new(&lens, 0.5);
        let got: Vec<(usize, f64)> = (0..5).map(|_| f.take(1.0)).collect();
        assert_eq!(got, [(0, 0.5), (1, 0.5), (1, 1.5), (0, 0.5), (1, 0.5)]);
        assert_eq!(f.repeats, 2);
    }

    #[test]
    fn a_still_is_one_piece_in_turn_with_the_rest() {
        // A 3 s video and a still: the still shows once while video is
        // left, then everything comes back oldest first, the still too.
        let lens = [3.0, f64::INFINITY];
        let mut f = Footage::new(&lens, 0.0);
        let got: Vec<(usize, f64)> = (0..9).map(|_| f.take(1.0)).collect();
        let (v, still) = (|at: f64| (0_usize, at), (1_usize, 0.0));
        assert_eq!(
            got,
            [
                v(0.0),
                still,
                v(1.0),
                v(2.0),
                v(0.0),
                still,
                v(1.0),
                v(2.0),
                v(0.0)
            ]
        );
        assert_eq!(f.repeats, 5);
        // Stills alone take turns like videos, and skip does not hide them.
        let lens = [f64::INFINITY; 3];
        let mut f = Footage::new(&lens, 2.0);
        let got: Vec<usize> = (0..7).map(|_| f.take(0.5).0).collect();
        assert_eq!(got, [0, 1, 2, 0, 1, 2, 0]);
        assert_eq!(f.repeats, 4);
    }
}
