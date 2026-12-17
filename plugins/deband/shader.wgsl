// Deband, after the algorithm mpv uses: average 4 samples at a random
// distance and angle (3 rounds, each one wider and stricter) and take the
// average only where it is within `threshold` of the pixel, so real detail
// and hard edges stay. Then dither where it smoothed, so the 8-bit output
// does not cut the gradient back into steps. Dither of 1 step leaves flat
// areas exactly as they were.

fn pcg(v: u32) -> u32 {
    let s = v * 747796405u + 2891336453u;
    let w = ((s >> ((s >> 28u) + 4u)) ^ s) * 277803737u;
    return (w >> 22u) ^ w;
}

// Random number in 0..1 for this pixel, frame and round.
fn rnd(p: vec2<u32>, k: u32) -> f32 {
    return f32(pcg(p.x ^ pcg(p.y ^ pcg(k)))) / 4294967296.0;
}

fn effect(uv: vec2<f32>) -> vec4<f32> {
    let c = sample(uv);
    if (c.a <= 0.0001) {
        return c;
    }
    let p = vec2<u32>(uv * fw.size);
    let frame = u32(max(fw.time, 0.0) * 60.0) * 16u + u32(fract(fw.seed) * 4096.0) * 1024u;
    let texel = px();
    var rgb = c.rgb;
    var smoothed = vec3<f32>(0.0);
    for (var i = 1u; i <= 3u; i++) {
        let k = f32(i);
        let d = rnd(p, frame + i * 2u) * p_radius() * k;
        let ang = rnd(p, frame + i * 2u + 1u) * 6.2831853;
        let o = d * vec2<f32>(cos(ang), sin(ang));
        let q = vec2<f32>(-o.y, o.x);
        let avg = 0.25 * (sample(uv + o * texel).rgb + sample(uv - o * texel).rgb
            + sample(uv + q * texel).rgb + sample(uv - q * texel).rgb);
        let near = abs(rgb - avg) < vec3<f32>(p_threshold() / (255.0 * k));
        rgb = select(rgb, avg, near);
        smoothed = max(smoothed, select(vec3<f32>(0.0), vec3<f32>(1.0), near));
    }
    let n = vec3<f32>(rnd(p, frame + 8u), rnd(p, frame + 9u), rnd(p, frame + 10u)) - vec3<f32>(0.5);
    rgb = rgb + n * smoothed * (p_dither() / 255.0);
    return vec4<f32>(clamp(rgb, vec3<f32>(0.0), vec3<f32>(c.a)), c.a);
}
