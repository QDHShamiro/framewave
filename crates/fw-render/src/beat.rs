//! The project's beat grid for plugin shaders: `fw.beat` and `fw.bar` run
//! 0..1 from one `beat` / `downbeat` marker to the next.

use fw_core::Marker;

/// Sorted beat and bar start times on the timeline, built once per frame.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct BeatGrid {
    beats: Vec<f64>,
    bars: Vec<f64>,
}

impl BeatGrid {
    /// Markers labelled `beat` or `downbeat` (any case) are beats; downbeats
    /// also start bars. Other markers are ignored.
    pub fn new(markers: &[Marker]) -> BeatGrid {
        let mut g = BeatGrid::default();
        for m in markers.iter().filter(|m| m.t.is_finite()) {
            match m.label.trim().to_ascii_lowercase().as_str() {
                "beat" => g.beats.push(m.t),
                "downbeat" => {
                    g.beats.push(m.t);
                    g.bars.push(m.t);
                }
                _ => {}
            }
        }
        for v in [&mut g.beats, &mut g.bars] {
            v.sort_by(f64::total_cmp);
            v.dedup_by(|a, b| (*a - *b).abs() < 1e-3);
        }
        g
    }

    /// 0..1 through the beat at timeline time `t`; 0 before the first beat
    /// and from the last one on.
    pub fn beat(&self, t: f64) -> f32 {
        phase(&self.beats, t)
    }

    /// 0..1 from one downbeat to the next; 0 without downbeats.
    pub fn bar(&self, t: f64) -> f32 {
        phase(&self.bars, t)
    }
}

/// Seconds before a grid line that still count as on it: frame times such
/// as `from + k / fps` can land a hair before a marker snapped to a frame.
const ON_LINE: f64 = 1e-6;

/// Where `t` lies between the two grid lines around it.
fn phase(grid: &[f64], t: f64) -> f32 {
    let i = grid.partition_point(|&b| b <= t + ON_LINE);
    if i == 0 || i == grid.len() {
        return 0.0;
    }
    let (a, b) = (grid[i - 1], grid[i]);
    ((t - a) / (b - a)).max(0.0) as f32
}

#[cfg(test)]
mod tests {
    use super::*;

    fn marker(t: f64, label: &str) -> Marker {
        Marker {
            t,
            label: label.into(),
            auto: false,
        }
    }

    #[test]
    fn phases_run_from_marker_to_marker() {
        let g = BeatGrid::new(&[
            marker(2.0, "beat"),
            marker(0.0, "Downbeat"),
            marker(1.0, "beat"),
            marker(1.0, "beat"),
            marker(0.5, "intro"),
            marker(3.0, "downbeat"),
        ]);
        assert_eq!(g.beat(-0.1), 0.0);
        assert_eq!(g.beat(0.25), 0.25);
        assert_eq!(g.beat(1.5), 0.5);
        assert_eq!(g.beat(2.75), 0.75);
        assert_eq!(g.beat(3.0), 0.0, "after the last beat");
        assert_eq!(g.bar(1.5), 0.5);
        assert_eq!(g.bar(3.5), 0.0);
    }

    #[test]
    fn a_frame_a_hair_before_a_beat_is_on_it() {
        // 24 fps export from frame 1: frame 5 is at 1/24 + 4/24, one ulp
        // before the marker snapped to 5/24.
        let on = 5.0 / 24.0;
        let t = 1.0 / 24.0 + 4.0 / 24.0;
        assert!(t < on, "the case this test is about");
        let g = BeatGrid::new(&[
            marker(0.0, "downbeat"),
            marker(on, "downbeat"),
            marker(1.0, "beat"),
        ]);
        assert_eq!((g.beat(t), g.bar(t)), (0.0, 0.0));
        let before = on - 0.5 / 24.0;
        assert!(
            (g.beat(before) - 0.9).abs() < 1e-6,
            "a real half frame before"
        );
    }

    #[test]
    fn no_downbeats_means_no_bar() {
        let g = BeatGrid::new(&[marker(0.0, "beat"), marker(0.5, "beat")]);
        assert_eq!(g.beat(0.25), 0.5);
        assert_eq!(g.bar(0.25), 0.0);
        assert_eq!(BeatGrid::new(&[]).beat(1.0), 0.0);
    }
}
