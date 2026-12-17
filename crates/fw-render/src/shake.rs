//! Camera shake: a smooth, repeatable wobble of a layer's position and
//! angle, plus just enough zoom that a full-frame picture never shows its
//! edges. It runs inside `place`, so the shutter blurs it like any move.

use fw_core::Clip;

use crate::shutter::Place;

/// Adds the shake of `c` at strength `amount` (fraction of the canvas
/// width) and local time `local` to `p`.
pub fn apply(p: &mut Place, c: &Clip, local: f64, amount: f64, canvas: (f64, f64)) {
    let tr = &c.transform;
    let reach = amount * canvas.0;
    let tilt = tr.shake_rotation * amount / 0.02;
    if covers(p, canvas) {
        let zoom = cover_zoom(p, canvas, reach, tilt);
        p.size = p.size.map(|v| v * zoom);
    }
    let x = local * tr.shake_speed;
    let s = seed(&c.id);
    p.center[0] += reach * noise(mix(s ^ 1), x);
    p.center[1] += reach * noise(mix(s ^ 2), x);
    p.rot += (tilt * noise(mix(s ^ 3), x)).to_radians();
}

/// Smooth noise in -1..1 at `x` (one wobble per unit): two octaves of value
/// noise, the same for the same seed on every run and machine.
pub fn noise(seed: u64, x: f64) -> f64 {
    (value(seed, x) + 0.5 * value(mix(!seed), 2.0 * x + 0.5)) / 1.5
}

/// Stable seed of a clip id (FNV-1a), so a shake looks the same every time.
pub fn seed(id: &str) -> u64 {
    id.bytes().fold(0xcbf2_9ce4_8422_2325, |h, b| {
        (h ^ b as u64).wrapping_mul(0x0100_0000_01b3)
    })
}

/// Random values in -1..1 at whole numbers, eased in between.
fn value(seed: u64, x: f64) -> f64 {
    let i = x.floor();
    let f = x - i;
    let at = |n: f64| {
        let z = mix(seed ^ (n as i64 as u64).wrapping_mul(0xd1b5_4a32_d192_ed03));
        (z >> 11) as f64 / (1u64 << 53) as f64 * 2.0 - 1.0
    };
    let (a, b) = (at(i), at(i + 1.0));
    a + (b - a) * f * f * (3.0 - 2.0 * f)
}

/// The splitmix64 finaliser: spreads every input bit over the output.
fn mix(z: u64) -> u64 {
    let z = z.wrapping_add(0x9e37_79b9_7f4a_7c15);
    let z = (z ^ (z >> 30)).wrapping_mul(0xbf58_476d_1ce4_e5b9);
    let z = (z ^ (z >> 27)).wrapping_mul(0x94d0_49bb_1331_11eb);
    z ^ (z >> 31)
}

/// True when the layer fills the canvas, unturned and uncropped (full-frame
/// video and images, colour clips, adjustment layers).
fn covers(p: &Place, (w, h): (f64, f64)) -> bool {
    let (hw, hh) = (p.size[0] / 2.0, p.size[1] / 2.0);
    let (tx, ty) = (w * 0.01, h * 0.01);
    p.rot == 0.0
        && p.crop.iter().all(|v| *v == 0.0)
        && p.center[0] - hw <= tx
        && p.center[0] + hw >= w - tx
        && p.center[1] - hh <= ty
        && p.center[1] + hh >= h - ty
}

/// Smallest zoom (at least 1) that keeps the canvas covered while the layer
/// drifts up to `reach` pixels with 10 % headroom and turns up to `tilt`
/// degrees. Centred full-frame and unturned this is `1 + 2.2 * reach / min(w, h)`.
fn cover_zoom(p: &Place, (w, h): (f64, f64), reach: f64, tilt: f64) -> f64 {
    let phi = tilt.abs().min(45.0).to_radians();
    let (c, s) = (phi.cos(), phi.sin());
    let ex = w / 2.0 + (p.center[0] - w / 2.0).abs();
    let ey = h / 2.0 + (p.center[1] - h / 2.0).abs();
    let drift = 1.1 * reach * (c + s);
    let zx = 2.0 * (ex * c + ey * s + drift) / p.size[0];
    let zy = 2.0 * (ex * s + ey * c + drift) / p.size[1];
    zx.max(zy).max(1.0)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::shutter::place;
    use fw_core::{Anim, Ease, Key};

    const CANVAS: (u32, u32) = (1920, 1080);
    const FULL: (f64, f64) = (1920.0, 1080.0);

    fn shaking(amount: f64) -> Clip {
        let mut c = Clip::new(0.0, 4.0);
        c.id = "c7".into();
        c.transform.shake = Anim::Const(amount);
        c
    }

    /// Is the canvas point `q` inside the placed layer?
    fn inside(p: &Place, q: [f64; 2]) -> bool {
        let (dx, dy) = (q[0] - p.center[0], q[1] - p.center[1]);
        let (cs, sn) = (p.rot.cos(), p.rot.sin());
        let (lx, ly) = (dx * cs + dy * sn, -dx * sn + dy * cs);
        lx.abs() <= p.size[0] / 2.0 + 1e-6 && ly.abs() <= p.size[1] / 2.0 + 1e-6
    }

    #[test]
    fn noise_is_repeatable_bounded_and_smooth() {
        let s = seed("c1");
        assert_eq!(s, seed("c1"));
        assert_ne!(s, seed("c2"));
        let xs: Vec<f64> = (0..20_000).map(|i| i as f64 * 0.0137 - 30.0).collect();
        let vals: Vec<f64> = xs.iter().map(|&x| noise(s, x)).collect();
        assert!(vals.iter().all(|v| v.abs() <= 1.0), "stays in -1..1");
        assert_eq!(vals, xs.iter().map(|&x| noise(s, x)).collect::<Vec<_>>());
        let spread = vals.iter().fold(0.0f64, |m, v| m.max(v.abs()));
        assert!(spread > 0.5, "it really moves: {spread}");
        let step = vals
            .windows(2)
            .fold(0.0f64, |m, w| m.max((w[1] - w[0]).abs()));
        assert!(step < 0.1, "no jumps between close times: {step}");
        assert_ne!(noise(s, 3.3), noise(seed("c2"), 3.3));
    }

    #[test]
    fn zero_amount_places_like_no_shake() {
        let mut still = shaking(0.0);
        still.transform.shake_speed = 30.0;
        still.transform.shake_rotation = 5.0;
        let plain = Clip::new(0.0, 4.0);
        for t in [0.0, 0.7, 1.3] {
            assert_eq!(
                place(&still, t, FULL, CANVAS, 1.0),
                place(&plain, t, FULL, CANVAS, 1.0)
            );
        }
    }

    #[test]
    fn shake_stays_in_bounds_and_never_shows_an_edge() {
        let mut c = shaking(0.02);
        c.transform.shake_rotation = 3.0;
        let corners = [[0.0, 0.0], [1920.0, 0.0], [1920.0, 1080.0], [0.0, 1080.0]];
        let mut moved = 0.0f64;
        for i in 0..400 {
            let p = place(&c, i as f64 * 0.01, FULL, CANVAS, 1.0);
            let (dx, dy) = (p.center[0] - 960.0, p.center[1] - 540.0);
            assert!(dx.abs() <= 0.02 * 1920.0 && dy.abs() <= 0.02 * 1920.0);
            assert!(p.rot.to_degrees().abs() <= 3.0 + 1e-9);
            assert!(corners.iter().all(|q| inside(&p, *q)), "edge shows at {i}");
            moved = moved.max(dx.hypot(dy));
        }
        assert!(moved > 10.0, "moves by {moved} px");
    }

    #[test]
    fn anchored_zoom_keeps_covering_while_it_shakes() {
        let mut c = shaking(0.015);
        c.transform.scale = Anim::Const(2.0);
        c.transform.anchor_x = Anim::Const(1.0);
        let corners = [[0.0, 0.0], [1920.0, 0.0], [1920.0, 1080.0], [0.0, 1080.0]];
        for i in 0..200 {
            let p = place(&c, i as f64 * 0.013, FULL, CANVAS, 1.0);
            assert!(corners.iter().all(|q| inside(&p, *q)), "edge shows at {i}");
        }
    }

    #[test]
    fn small_layers_shake_without_zoom() {
        let mut c = shaking(0.015);
        c.transform.shake = Anim::Keys(vec![
            Key {
                t: 0.0,
                v: 0.015,
                ease: Ease::Out,
            },
            Key {
                t: 0.35,
                v: 0.0,
                ease: Ease::Linear,
            },
        ]);
        let p = place(&c, 0.1, (400.0, 300.0), CANVAS, 1.0);
        assert_eq!(p.size, [400.0, 300.0]);
        assert_ne!(p.center, [960.0, 540.0]);
        assert_eq!(
            place(&c, 0.5, (400.0, 300.0), CANVAS, 1.0).center,
            [960.0, 540.0]
        );
    }
}
