//! Motion blur from movement: where a clip lands at a moment, how far it
//! travels while the shutter is open and how many samples that needs.

use fw_core::Clip;

/// Where a clip's layer lands on the canvas at one moment.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Place {
    pub size: [f64; 2],
    pub center: [f64; 2],
    /// Radians.
    pub rot: f64,
    pub opacity: f64,
    pub crop: [f64; 4],
}

/// Fade in / out factor at local time `local`.
pub fn fade(c: &Clip, local: f64) -> f64 {
    let mut f = 1.0;
    if c.fade_in > 0.0 {
        f *= (local / c.fade_in).clamp(0.0, 1.0);
    }
    if c.fade_out > 0.0 {
        f *= ((c.duration - local) / c.fade_out).clamp(0.0, 1.0);
    }
    f
}

/// Placement of `c` at local time `local`: its keyframes, its in / out /
/// loop animation and its camera shake. Scale and rotation turn around the
/// clip's anchor point. `layer` is the layer size before the clip's scale,
/// `scale` the preview scale (1 for export).
pub fn place(c: &Clip, local: f64, layer: (f64, f64), canvas: (u32, u32), scale: f64) -> Place {
    let tr = &c.transform;
    let pose = c.animate.pose(local, c.duration);
    let k = tr.scale.at(local) * pose.scale;
    let rot = (tr.rotation.at(local) + pose.rot).to_radians();
    let (w, h) = (canvas.0 as f64, canvas.1 as f64);
    let anchor = [
        (tr.anchor_x.at(local) - 0.5) * layer.0,
        (tr.anchor_y.at(local) - 0.5) * layer.1,
    ];
    let pivot = pivot_shift(anchor, k, rot);
    let mut p = Place {
        size: [layer.0 * k, layer.1 * k],
        center: [
            w / 2.0 + tr.x.at(local) * scale + pose.dx * w + pivot[0],
            h / 2.0 + tr.y.at(local) * scale + pose.dy * h + pivot[1],
        ],
        rot,
        opacity: tr.opacity.at(local) * fade(c, local) * pose.opacity,
        crop: [0, 1, 2, 3].map(|i| tr.crop[i].max(pose.crop[i]).clamp(0.0, 1.0)),
    };
    let amount = tr.shake.at(local).abs();
    if amount > 0.0 {
        crate::shake::apply(&mut p, c, local, amount, (w, h));
    }
    p
}

/// How far the layer centre moves so that the point `a` (pixels from the
/// unscaled layer centre) stays where it is while the layer scales by `k`
/// and turns by `rot` radians: `a - k * R(rot) * a`.
pub fn pivot_shift(a: [f64; 2], k: f64, rot: f64) -> [f64; 2] {
    let (cs, sn) = (rot.cos(), rot.sin());
    [
        a[0] - k * (a[0] * cs - a[1] * sn),
        a[1] - k * (a[0] * sn + a[1] * cs),
    ]
}

impl Place {
    fn corners(&self) -> [[f64; 2]; 4] {
        let (cs, sn) = (self.rot.cos(), self.rot.sin());
        let (hw, hh) = (self.size[0] / 2.0, self.size[1] / 2.0);
        [[-hw, -hh], [hw, -hh], [hw, hh], [-hw, hh]].map(|[x, y]| {
            [
                self.center[0] + x * cs - y * sn,
                self.center[1] + x * sn + y * cs,
            ]
        })
    }

    /// Farthest any corner moves between `self` and `o`, in pixels.
    pub fn travel(&self, o: &Place) -> f64 {
        self.corners()
            .iter()
            .zip(o.corners())
            .map(|(p, q)| (p[0] - q[0]).hypot(p[1] - q[1]))
            .fold(0.0, f64::max)
    }
}

/// Samples for a move of `travel` pixels during the shutter: one when it
/// barely moves, else about one every 2 pixels, capped at `max` (0 = 32).
pub fn samples(travel: f64, max: u32) -> u32 {
    let max = if max == 0 { 32 } else { max.clamp(2, 64) };
    if travel < 1.0 {
        return 1;
    }
    ((travel / 2.0).ceil() as u32 + 1).clamp(2, max)
}

/// Local times of `n` samples spread evenly over a shutter of `shutter`
/// seconds centred on `local`, kept inside the clip.
pub fn times(local: f64, shutter: f64, n: u32, duration: f64) -> Vec<f64> {
    (0..n)
        .map(|i| {
            let f = (i as f64 + 0.5) / n as f64 - 0.5;
            (local + f * shutter).clamp(0.0, duration.max(0.0))
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use fw_core::{Anim, Ease, Key};

    fn moving() -> Clip {
        let mut c = Clip::new(0.0, 2.0);
        c.transform.x = Anim::Keys(vec![
            Key {
                t: 0.0,
                v: 0.0,
                ease: Ease::Linear,
            },
            Key {
                t: 1.0,
                v: 600.0,
                ease: Ease::Linear,
            },
        ]);
        c
    }

    #[test]
    fn still_clips_get_one_sample() {
        let c = Clip::new(0.0, 2.0);
        let a = place(&c, 0.49, (1920.0, 1080.0), (1920, 1080), 1.0);
        let b = place(&c, 0.51, (1920.0, 1080.0), (1920, 1080), 1.0);
        assert_eq!(samples(a.travel(&b), 0), 1);
    }

    #[test]
    fn fast_moves_get_more_samples_up_to_the_cap() {
        let c = moving();
        let shutter = 0.5 / 30.0;
        let a = place(&c, 0.5 - shutter / 2.0, (400.0, 300.0), (1920, 1080), 1.0);
        let b = place(&c, 0.5 + shutter / 2.0, (400.0, 300.0), (1920, 1080), 1.0);
        let d = a.travel(&b);
        assert!(
            (d - 10.0).abs() < 1e-6,
            "600 px/s over 1/60 s = 10 px, got {d}"
        );
        assert_eq!(samples(d, 0), 6);
        assert_eq!(samples(500.0, 0), 32);
        assert_eq!(samples(500.0, 12), 12);
    }

    #[test]
    fn turning_counts_corner_travel() {
        let mut c = Clip::new(0.0, 2.0);
        c.transform.rotation = Anim::Keys(vec![
            Key {
                t: 0.0,
                v: 0.0,
                ease: Ease::Linear,
            },
            Key {
                t: 1.0,
                v: 90.0,
                ease: Ease::Linear,
            },
        ]);
        let a = place(&c, 0.0, (200.0, 200.0), (1920, 1080), 1.0);
        let b = place(&c, 1.0, (200.0, 200.0), (1920, 1080), 1.0);
        assert!((a.travel(&b) - 200.0).abs() < 1e-6);
    }

    /// Canvas position of the layer point (u, v), both 0..1, under `p`.
    fn at_uv(p: &Place, u: f64, v: f64) -> [f64; 2] {
        let (x, y) = ((u - 0.5) * p.size[0], (v - 0.5) * p.size[1]);
        let (cs, sn) = (p.rot.cos(), p.rot.sin());
        [p.center[0] + x * cs - y * sn, p.center[1] + x * sn + y * cs]
    }

    #[test]
    fn pivot_shift_keeps_the_anchor_point() {
        assert_eq!(pivot_shift([0.0, 0.0], 3.0, 1.0), [0.0, 0.0]);
        assert_eq!(pivot_shift([100.0, 0.0], 2.0, 0.0), [-100.0, 0.0]);
        let r = pivot_shift([100.0, 0.0], 1.0, std::f64::consts::FRAC_PI_2);
        assert!((r[0] - 100.0).abs() < 1e-9 && (r[1] + 100.0).abs() < 1e-9);
    }

    #[test]
    fn the_anchor_stays_put_while_scaling_and_turning() {
        let mut c = Clip::new(0.0, 2.0);
        c.transform.x = Anim::Const(-100.0);
        c.transform.anchor_x = Anim::Const(1.0);
        c.transform.anchor_y = Anim::Const(0.25);
        let layer = (400.0, 300.0);
        let rest = place(&c, 0.0, layer, (1920, 1080), 1.0);
        assert_eq!(rest.center, [860.0, 540.0], "an anchor alone moves nothing");
        let fixed = at_uv(&rest, 1.0, 0.25);
        for (k, deg) in [(2.0, 0.0), (0.5, 0.0), (1.0, 90.0), (1.7, -33.0)] {
            c.transform.scale = Anim::Const(k);
            c.transform.rotation = Anim::Const(deg);
            let p = place(&c, 0.0, layer, (1920, 1080), 1.0);
            let q = at_uv(&p, 1.0, 0.25);
            let off = (q[0] - fixed[0]).hypot(q[1] - fixed[1]);
            assert!(off < 1e-9, "scale {k}, {deg} deg: anchor moved {off} px");
            assert!(
                at_uv(&p, 0.5, 0.5) != at_uv(&rest, 0.5, 0.5),
                "the centre moves"
            );
        }
    }

    #[test]
    fn sample_times_are_centred_and_stay_in_the_clip() {
        let t = times(1.0, 0.1, 4, 2.0);
        assert_eq!(t.len(), 4);
        assert!((t.iter().sum::<f64>() / 4.0 - 1.0).abs() < 1e-9);
        assert!((t[0] - 0.9625).abs() < 1e-9 && (t[3] - 1.0375).abs() < 1e-9);
        assert!(times(0.0, 0.1, 4, 2.0).iter().all(|&x| x >= 0.0));
    }
}
