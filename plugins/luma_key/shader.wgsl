fn effect(uv: vec2<f32>) -> vec4<f32> {
    let c = sample(uv);
    if (c.a <= 0.0001) {
        return c;
    }
    var l = luma(c.rgb / c.a);
    if (p_invert() >= 0.5) {
        l = 1.0 - l;
    }
    let s = max(p_softness(), 0.001);
    let keep = smoothstep(p_threshold(), p_threshold() + s, l);
    return c * keep;
}
