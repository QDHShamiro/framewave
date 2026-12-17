//! The main face of each sample: picked so it does not jump between
//! people, bridged over short misses and smoothed one shot at a time.

use fw_vision::face::Face;

use super::MAX_GAP;
use crate::reframe::smooth_path;

/// Weight bonus for the face that continues the previous pick (x 1 + this).
const CONTINUITY: f32 = 1.5;
/// Centre distance (share of the frame) from which a face no longer counts
/// as the previous pick.
const NEAR: f32 = 0.15;
/// Least [`closeness`] of one face in one shot from one sample to the next;
/// a cut to another shot or person falls below it.
const SAME: f32 = 0.3;
/// Most a face's width grows or shrinks from one sample to the next in one
/// shot.
const GROW: f32 = 1.35;
/// The previous pick is forgotten after this many seconds.
const MEMORY: f64 = 1.0;
/// Dead zone of the smoothed main face's centre and size (share of the
/// frame).
const DEAD: f64 = 0.02;

/// How much a face looks like the subject: confident, big and central.
fn weight(f: &Face) -> f32 {
    let (cx, cy) = f.center();
    let off = (cx - 0.5).powi(2) + (cy - 0.5).powi(2);
    f.score * (f.w * f.h).sqrt() * (-off / (2.0 * 0.35 * 0.35)).exp()
}

/// 1 when `a` sits where `b` was, falling to 0 at [`NEAR`] (or no overlap).
fn closeness(a: &Face, b: &Face) -> f32 {
    let ((ax, ay), (bx, by)) = (a.center(), b.center());
    let dist = ((ax - bx).powi(2) + (ay - by).powi(2)).sqrt();
    a.iou(b).max(1.0 - dist / NEAR).max(0.0)
}

/// Index of the main face: the best [`weight`], where the face nearest to
/// the previous pick gets a continuity bonus.
fn pick(faces: &[Face], prev: Option<&Face>) -> Option<usize> {
    let near = prev.and_then(|p| {
        faces
            .iter()
            .enumerate()
            .map(|(i, f)| (i, closeness(f, p)))
            .filter(|(_, c)| *c > 0.0)
            .max_by(|a, b| a.1.total_cmp(&b.1))
    });
    faces
        .iter()
        .enumerate()
        .map(|(i, f)| {
            let bonus = match near {
                Some((j, c)) if j == i => 1.0 + CONTINUITY * c,
                _ => 1.0,
            };
            (i, weight(f) * bonus)
        })
        .max_by(|a, b| a.1.total_cmp(&b.1))
        .map(|(i, _)| i)
}

/// Whether `b`, one sample after `a`, is the same face in the same shot:
/// about as near (see [`SAME`]) and as big (see [`GROW`]).
pub(super) fn same_shot(a: &Face, b: &Face) -> bool {
    closeness(a, b) >= SAME && a.w.max(b.w) <= GROW * a.w.min(b.w)
}

/// Whether there are `faces` and none of them is near one of `known`.
fn all_new(faces: &[Face], known: &[Face]) -> bool {
    !faces.is_empty()
        && faces
            .iter()
            .all(|f| known.iter().all(|k| closeness(f, k) <= 0.0))
}

/// The main face of every sample. When the last pick is not found but other
/// faces are, the sample is held back (left empty) for up to [`MAX_GAP`]:
/// most likely a missed detection, which [`bridge`] fills once the pick is
/// back. If it stays away longer, comes back too late to bridge, loses the
/// pick, or the clip ends first, the samples held back pick afresh.
pub(super) fn pick_mains(found: &[(f64, Vec<Face>)]) -> Vec<Option<Face>> {
    let mut mains = vec![None; found.len()];
    let mut last: Option<(usize, Face)> = None;
    let mut held = Vec::new();
    for (i, (t, faces)) in found.iter().enumerate() {
        if faces.is_empty() {
            continue;
        }
        let prev = last.filter(|&(k, _)| t - found[k].0 <= MEMORY);
        if let Some((k, p)) = prev
            && all_new(faces, &[p])
            && t - found[k].0 <= MAX_GAP + 1e-9
        {
            // Missing here: probably missed, so hold the sample back.
            held.push(i);
            continue;
        }
        last = pick_run(found, &[i], prev, &mut mains);
        // Back: bridge() fills the samples held back.
        let back = prev
            .zip(last)
            .is_some_and(|((k, p), (_, m))| bridges(found, k, i, &p, &m));
        if !held.is_empty() && !back {
            // Gone: the samples held back pick afresh, and this one goes on
            // from their pick.
            let fresh = pick_run(found, &held, None, &mut mains);
            last = pick_run(found, &[i], fresh.or(prev), &mut mains);
        }
        held.clear();
    }
    pick_run(found, &held, None, &mut mains);
    mains
}

/// Picks the main face of samples `ks` in turn, each continuing the pick
/// before it (the first continues `prev`). Returns the last pick and its
/// sample.
fn pick_run(
    found: &[(f64, Vec<Face>)],
    ks: &[usize],
    mut prev: Option<(usize, Face)>,
    mains: &mut [Option<Face>],
) -> Option<(usize, Face)> {
    for &k in ks {
        let faces = &found[k].1;
        if let Some(j) = pick(faces, prev.map(|p| p.1).as_ref()) {
            mains[k] = Some(faces[j]);
            prev = Some((k, faces[j]));
        }
    }
    prev
}

/// Whether [`bridge`] fills the samples between sightings `i` and `j` of
/// faces `a` and `b`: at most [`MAX_GAP`] missing, the faces near each other.
fn bridges(found: &[(f64, Vec<Face>)], i: usize, j: usize, a: &Face, b: &Face) -> bool {
    let missing = (found[j].0 - found[i].0) / (j - i) as f64 * (j - i - 1) as f64;
    j > i + 1 && missing <= MAX_GAP + 1e-9 && closeness(a, b) > 0.0
}

/// Fills short gaps between two sightings of the same face. A sample in the
/// gap whose faces are all new to both sightings is a short cut to someone
/// else: it keeps a main face of its own.
pub(super) fn bridge(found: &[(f64, Vec<Face>)], mains: &mut [Option<Face>]) {
    let seen: Vec<(usize, Face)> = mains
        .iter()
        .enumerate()
        .filter_map(|(i, m)| m.map(|f| (i, f)))
        .collect();
    for pair in seen.windows(2) {
        let ((i, a), (j, b)) = (pair[0], pair[1]);
        if !bridges(found, i, j, &a, &b) {
            continue;
        }
        let (start, span) = (found[i].0, found[j].0 - found[i].0);
        let known = [found[i].1.as_slice(), &found[j].1].concat();
        let mut other = None;
        for (slot, (t, faces)) in mains[i + 1..j].iter_mut().zip(&found[i + 1..j]) {
            *slot = if all_new(faces, &known) {
                other = pick(faces, other.as_ref()).map(|k| faces[k]);
                other
            } else {
                Some(lerp(&a, &b, ((t - start) / span) as f32))
            };
        }
    }
}

/// Smooths the centre and the size of the main face like the reframe
/// camera (running median, dead zone), one stretch of the same face in one
/// shot at a time, so a cut never blends two shots.
pub(super) fn smooth(mains: &mut [Option<Face>]) {
    let same =
        |a: &Option<Face>, b: &Option<Face>| a.zip(*b).is_some_and(|(a, b)| same_shot(&a, &b));
    for run in mains.chunk_by_mut(same) {
        let faces: Vec<Face> = run.iter().flatten().copied().collect();
        if faces.is_empty() {
            continue;
        }
        let path = |f: fn(&Face) -> f32, dead: f64| {
            smooth_path(&faces.iter().map(|x| f(x) as f64).collect::<Vec<_>>(), dead)
        };
        let cx = path(|f| f.center().0, DEAD);
        let cy = path(|f| f.center().1, DEAD);
        let (w, h) = (path(|f| f.w, DEAD), path(|f| f.h, DEAD));
        for (k, (slot, f)) in run.iter_mut().zip(&faces).enumerate() {
            let (x, y, w, h) = (cx[k] as f32, cy[k] as f32, w[k] as f32, h[k] as f32);
            let (dx, dy) = (x - f.center().0, y - f.center().1);
            *slot = Some(Face {
                x: x - w / 2.0,
                y: y - h / 2.0,
                w,
                h,
                score: f.score,
                landmarks: f.landmarks.map(|[lx, ly]| [lx + dx, ly + dy]),
            });
        }
    }
}

pub(super) fn lerp(a: &Face, b: &Face, k: f32) -> Face {
    let mix = |p: f32, q: f32| p + (q - p) * k;
    Face {
        x: mix(a.x, b.x),
        y: mix(a.y, b.y),
        w: mix(a.w, b.w),
        h: mix(a.h, b.h),
        score: mix(a.score, b.score),
        landmarks: std::array::from_fn(|i| {
            [
                mix(a.landmarks[i][0], b.landmarks[i][0]),
                mix(a.landmarks[i][1], b.landmarks[i][1]),
            ]
        }),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::faces::{Detections, FaceTrack};

    fn face(cx: f32, cy: f32, size: f32, score: f32) -> Face {
        Face {
            x: cx - size / 2.0,
            y: cy - size / 2.0,
            w: size,
            h: size,
            score,
            landmarks: [[cx, cy]; 5],
        }
    }

    #[test]
    fn main_face_is_big_central_and_sticks() {
        let left = face(0.35, 0.4, 0.22, 0.9);
        let right = face(0.65, 0.4, 0.18, 0.9);
        // On its own the bigger face wins.
        assert_eq!(pick(&[right, left], None), Some(1));
        let small_centre = face(0.5, 0.5, 0.05, 0.95);
        let big_edge = face(0.85, 0.5, 0.25, 0.9);
        assert_eq!(pick(&[small_centre, big_edge], None), Some(1));
        // Right after the right face was picked, it keeps the pick.
        let was = face(0.66, 0.41, 0.18, 0.9);
        assert_eq!(pick(&[right, left], Some(&was)), Some(0));
        // A clearly better face still takes over.
        let close_up = face(0.35, 0.45, 0.5, 0.95);
        assert_eq!(pick(&[right, close_up], Some(&was)), Some(1));
        assert_eq!(pick(&[], Some(&was)), None);

        // Over a track: two people, the pick does not flip to the other one.
        let found = (0..8)
            .map(|k| {
                let other = face(0.3, 0.4, 0.2 + 0.004 * k as f32, 0.9);
                (
                    k as f64 * 0.25,
                    if k == 0 {
                        vec![right]
                    } else {
                        vec![other, right]
                    },
                )
            })
            .collect();
        let track = FaceTrack::new(found);
        for s in &track.samples {
            let m = s.main.unwrap();
            assert!((m.center().0 - 0.65).abs() < 0.02, "t {}: {m:?}", s.t);
        }
    }

    #[test]
    fn track_interpolates_and_bridges_short_gaps() {
        let a = face(0.40, 0.5, 0.2, 0.9);
        let b = face(0.44, 0.5, 0.2, 0.9);
        let found = vec![
            (10.0, vec![a]),
            (10.25, vec![a]),
            (10.5, vec![a]),
            // 0.5 s without the face: bridged.
            (10.75, vec![]),
            (11.0, vec![]),
            (11.25, vec![b]),
            (11.5, vec![b]),
            (11.75, vec![b]),
            // 0.75 s without it: a real gap.
            (12.0, vec![]),
            (12.25, vec![]),
            (12.5, vec![]),
            (12.75, vec![b]),
        ];
        let track = FaceTrack::new(found);
        assert!(track.samples[3].main.is_some() && track.samples[4].main.is_some());
        assert!(track.samples[9].main.is_none() && track.samples[10].main.is_none());
        assert_eq!(track.samples[3].faces.len(), 0, "raw faces stay as found");
        assert!((track.found_share() - 9.0 / 12.0).abs() < 1e-9);

        // Interpolated between samples, held half a step at the ends.
        let at = |t: f64| track.main_at(t).map(|f| f.center().0);
        let mid = at(10.875).unwrap();
        assert!(mid > 0.39 && mid < 0.45, "{mid}");
        assert!(at(11.8).is_some(), "held after the last sighting");
        assert!(
            at(11.9).is_none() && at(12.2).is_none(),
            "no face in the gap"
        );
        assert!(at(12.7).is_some() && at(12.8).is_some());
        assert!(at(12.9).is_none(), "past the last sample");
        assert!(at(9.9).is_some() && at(9.8).is_none());
        assert_eq!(FaceTrack::default().main_at(1.0), None);

        // A face far away after the gap is someone else: no bridge.
        let far = face(0.9, 0.5, 0.2, 0.9);
        let track = FaceTrack::new(vec![(0.0, vec![a]), (0.25, vec![]), (0.5, vec![far])]);
        assert!(track.samples[1].main.is_none());
    }

    #[test]
    fn smoothing_calms_jitter_and_keeps_faces_whole() {
        let jitter: [f32; 6] = [0.0, 0.005, -0.005, 0.002, -0.002, 0.0];
        let found = jitter
            .iter()
            .enumerate()
            .map(|(k, &d)| (k as f64 * 0.25, vec![face(0.5 + d, 0.4, 0.2 + d, 0.9)]))
            .collect();
        let track = FaceTrack::new(found);
        let first = track.samples[0].main.unwrap();
        for s in &track.samples {
            let m = s.main.unwrap();
            assert_eq!(m.center(), first.center(), "dead zone holds the centre");
            assert_eq!((m.w, m.h), (first.w, first.h), "and the size");
            assert!((m.w - 0.2).abs() < 1e-6 && (m.landmarks[0][0] - m.center().0).abs() < 1e-6);
        }
    }

    /// Centre across of every sample's main face (`None` without one).
    fn mains_x(found: Detections) -> Vec<Option<f32>> {
        let track = FaceTrack::new(found);
        track
            .samples
            .iter()
            .map(|s| s.main.map(|m| m.center().0))
            .collect()
    }

    /// Samples at 4 per second, `faces(k)` in sample `k`.
    fn every_quarter(n: usize, faces: impl Fn(usize) -> Vec<Face>) -> Detections {
        (0..n).map(|k| (k as f64 * 0.25, faces(k))).collect()
    }

    fn near(got: &[Option<f32>], want: &[f32]) -> bool {
        got.len() == want.len()
            && got
                .iter()
                .zip(want)
                .all(|(g, w)| g.is_some_and(|g| (g - w).abs() < 1e-4))
    }

    #[test]
    fn a_missed_main_face_keeps_the_pick() {
        let (l, c, r) = (
            face(0.2, 0.5, 0.15, 0.9),
            face(0.516, 0.5, 0.15, 0.9),
            face(0.818, 0.5, 0.15, 0.9),
        );
        // The centre face is missed once (t 1.0): held back, then bridged,
        // and the pick stays on it although the left face is next best.
        let found = every_quarter(12, |k| if k == 4 { vec![l, r] } else { vec![l, c, r] });
        let got = mains_x(found);
        assert!(near(&got, &[0.516; 12]), "{got:?}");
        // When it leaves for good, the next best face takes over from the
        // first sample without it, once it has been gone for MAX_GAP.
        let found = every_quarter(12, |k| if k < 4 { vec![l, c, r] } else { vec![l, r] });
        let got = mains_x(found);
        let want: Vec<f32> = (0..12).map(|k| if k < 4 { 0.516 } else { 0.2 }).collect();
        assert!(near(&got, &want), "{got:?}");
        // The clip ends before it is back: the samples held back still get
        // a main face.
        let got = mains_x(every_quarter(5, |k| if k < 4 { vec![c] } else { vec![r] }));
        assert!(near(&got, &[0.516, 0.516, 0.516, 0.516, 0.818]), "{got:?}");
    }

    #[test]
    fn held_samples_pick_afresh_unless_bridged() {
        let (small, big) = (face(0.2, 0.5, 0.08, 0.9), face(0.5, 0.5, 0.4, 0.9));
        let x = |found: Detections| -> Vec<Option<f32>> {
            let got = mains_x(found);
            got.iter()
                .map(|v| v.map(|v| (v * 100.0).round() / 100.0))
                .collect()
        };
        // Back, but the big face wins the pick: the held sample shows it too.
        let found = vec![
            (0.0, vec![small]),
            (0.25, vec![big]),
            (0.5, vec![small, big]),
        ];
        assert_eq!(x(found), [Some(0.2), Some(0.5), Some(0.5)]);
        // Back too late to bridge: the held sample keeps its own face.
        let found = vec![
            (0.0, vec![small]),
            (0.25, vec![big]),
            (0.5, vec![]),
            (0.75, vec![]),
            (1.0, vec![small]),
        ];
        assert_eq!(x(found), [Some(0.2), Some(0.5), None, None, Some(0.2)]);
    }

    #[test]
    fn a_cut_switches_halfway_and_never_aims_between_faces() {
        let (l, r) = (face(0.2, 0.5, 0.2, 0.9), face(0.8, 0.5, 0.2, 0.9));
        let track = FaceTrack::new(every_quarter(7, |k| vec![if k < 3 { l } else { r }]));
        let x = |t: f64| {
            track
                .main_at(t)
                .map(|m| (m.center().0 * 100.0).round() / 100.0)
        };
        assert_eq!(
            (x(0.55), x(0.62), x(0.63), x(0.7)),
            (Some(0.2), Some(0.2), Some(0.8), Some(0.8))
        );
        for k in 0..=25 {
            let cx = x(0.5 + k as f64 * 0.01).unwrap();
            assert!(cx == 0.2 || cx == 0.8, "{cx}");
        }
    }

    #[test]
    fn each_shot_is_smoothed_on_its_own() {
        // A step to a nearby face in the next shot, both ways: no sample
        // takes the other shot's place.
        let step = [0.27, 0.27, 0.40, 0.40, 0.40, 0.40];
        for xs in [step.to_vec(), step.iter().rev().copied().collect()] {
            let got = mains_x(every_quarter(6, |k| vec![face(xs[k], 0.5, 0.2, 0.9)]));
            assert!(near(&got, &xs), "{got:?}");
        }
        // A half-second shot of someone else keeps its own face.
        let xs = [0.3, 0.3, 0.3, 0.75, 0.75, 0.3, 0.3, 0.3];
        let got = mains_x(every_quarter(8, |k| vec![face(xs[k], 0.5, 0.2, 0.9)]));
        assert!(near(&got, &xs), "{got:?}");
        // A cut to a closer shot of the same face keeps both sizes.
        let sizes = [0.15, 0.15, 0.25, 0.25, 0.25];
        let track = FaceTrack::new(every_quarter(5, |k| vec![face(0.5, 0.5, sizes[k], 0.9)]));
        let got: Vec<f32> = track.samples.iter().map(|s| s.main.unwrap().w).collect();
        assert!(
            got.iter().zip(sizes).all(|(g, w)| (g - w).abs() < 1e-6),
            "{got:?}"
        );
    }
}
