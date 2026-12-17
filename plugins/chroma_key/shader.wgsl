// Distance of each pixel's colour to the key colour in a hue/chroma plane:
// close and saturated means "screen" and turns transparent.
fn key_dir() -> vec2<f32> {
    let h = radians(p_hue());
    return vec2<f32>(cos(h), sin(h));
}

// Chroma as a 2D vector (opponent colour axes), length = saturation.
fn chroma(rgb: vec3<f32>) -> vec2<f32> {
    let a = rgb.r - 0.5 * (rgb.g + rgb.b);
    let b = 0.8660254 * (rgb.g - rgb.b);
    return vec2<f32>(a, b);
}

fn effect(uv: vec2<f32>) -> vec4<f32> {
    let c = sample(uv);
    if (c.a <= 0.0001) {
        return c;
    }
    var rgb = c.rgb / c.a;
    let k = key_dir();
    let ch = chroma(rgb);
    // How much of the pixel points toward the key colour, minus the rest.
    let along = dot(ch, k);
    let across = abs(ch.x * k.y - ch.y * k.x);
    let score = along - across;
    let t = p_tolerance() * 0.6;
    let s = max(p_softness() * 0.4, 0.002);
    let keep = 1.0 - smoothstep(t * 0.5, t * 0.5 + s, score);
    // Spill: pull the key colour out of what stays.
    let excess = max(along, 0.0) * p_spill() * (1.0 - keep * 0.5);
    let kc = vec3<f32>(k.x, -0.5 * k.x + 0.8660254 * k.y, -0.5 * k.x - 0.8660254 * k.y) * (2.0 / 3.0);
    rgb = clamp(rgb - kc * excess, vec3<f32>(0.0), vec3<f32>(1.0));
    let a = c.a * keep;
    return vec4<f32>(rgb * a, a);
}
