fn effect(uv: vec2<f32>) -> vec4<f32> {
    let step_t = floor(fw.time * p_rate());
    let row = floor(uv.y * 28.0);
    let h = hash21(vec2<f32>(row, step_t));
    var shift = 0.0;
    if (h > 1.0 - p_amount() * 0.5) {
        shift = (hash21(vec2<f32>(row + 7.0, step_t)) - 0.5) * 0.12 * p_amount();
    }
    let split = 0.012 * p_amount();
    let u = uv + vec2<f32>(shift, 0.0);
    let r = sample(fw_mirror(u + vec2<f32>(split, 0.0)));
    let g = sample(fw_mirror(u));
    let b = sample(fw_mirror(u - vec2<f32>(split, 0.0)));
    return vec4<f32>(r.r, g.g, b.b, max(max(r.a, g.a), b.a));
}
