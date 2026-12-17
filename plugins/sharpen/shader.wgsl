// Port of RCAS (robust contrast adaptive sharpening) from AMD FidelityFX
// FSR1, MIT licence: see LICENSE in this folder. It uses the 4 direct
// neighbours, picks the strongest lobe that keeps every channel inside
// 0..1, backs off on lone noisy pixels and then clamps the result to
// `halo` around the local min and max so edges get no visible ringing.

// The strongest lobe RCAS allows: 0.25 - 1/16.
const RCAS_LIMIT: f32 = 0.1875;

// A neighbour as straight colour; transparent ones count as the centre.
fn tap(uv: vec2<f32>, centre: vec3<f32>) -> vec3<f32> {
    let c = sample(uv);
    if (c.a <= 0.0001) {
        return centre;
    }
    return clamp(c.rgb / c.a, vec3<f32>(0.0), vec3<f32>(1.0));
}

// Luma times two, the cheap form RCAS uses for noise detection.
fn luma2(c: vec3<f32>) -> f32 {
    return c.b * 0.5 + (c.r * 0.5 + c.g);
}

fn effect(uv: vec2<f32>) -> vec4<f32> {
    let src = sample(uv);
    if (src.a <= 0.0001) {
        return src;
    }
    let e = clamp(src.rgb / src.a, vec3<f32>(0.0), vec3<f32>(1.0));
    let o = px();
    let b = tap(uv - vec2<f32>(0.0, o.y), e);
    let d = tap(uv - vec2<f32>(o.x, 0.0), e);
    let f = tap(uv + vec2<f32>(o.x, 0.0), e);
    let h = tap(uv + vec2<f32>(0.0, o.y), e);

    // Noise: how far the centre stands out from its ring, relative to the
    // local contrast. A lone bright or dark pixel halves the sharpening.
    let bl = luma2(b);
    let dl = luma2(d);
    let el = luma2(e);
    let fl = luma2(f);
    let hl = luma2(h);
    let spread = max(max(max(bl, dl), max(el, fl)), hl) - min(min(min(bl, dl), min(el, fl)), hl);
    let stand_out = abs(0.25 * (bl + dl + fl + hl) - el);
    let nz = 1.0 - 0.5 * clamp(stand_out / max(spread, 1e-5), 0.0, 1.0);

    // The largest negative lobe that keeps every channel inside 0..1.
    let mn4 = min(min(b, d), min(f, h));
    let mx4 = max(max(b, d), max(f, h));
    let hit_min = min(mn4, e) / (4.0 * max(mx4, vec3<f32>(1e-5)));
    let hit_max = (vec3<f32>(1.0) - max(mx4, e)) / min(4.0 * mn4 - vec3<f32>(4.0), vec3<f32>(-1e-5));
    let lobe3 = max(-hit_min, hit_max);
    let lobe = max(-RCAS_LIMIT, min(max(max(lobe3.r, lobe3.g), lobe3.b), 0.0)) * p_amount() * nz;
    var rgb = (lobe * (b + d + f + h) + e) / (4.0 * lobe + 1.0);

    // Halo limit: overshoot past the local range stays within `halo`.
    let lo = min(mn4, e) - vec3<f32>(p_halo());
    let hi = max(mx4, e) + vec3<f32>(p_halo());
    rgb = clamp(clamp(rgb, lo, hi), vec3<f32>(0.0), vec3<f32>(1.0));
    return vec4<f32>(rgb * src.a, src.a);
}
