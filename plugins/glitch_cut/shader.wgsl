fn transition(uv: vec2<f32>, progress: f32) -> vec4<f32> {
    let blocks = vec2<f32>(16.0, 24.0);
    let cell = floor(uv * blocks);
    let step_t = floor(fw.time * 30.0);
    let h = hash21(cell + vec2<f32>(step_t, 0.0));
    let strength = sin(progress * 3.14159265);
    let shift = vec2<f32>((hash21(cell.yx + vec2<f32>(3.0, step_t)) - 0.5) * 0.08 * strength, 0.0);
    let split = vec2<f32>(0.015 * strength, 0.0);
    let u = uv + shift;
    let ur = fw_mirror(u + split);
    let ug = fw_mirror(u);
    let ub = fw_mirror(u - split);
    var use_b = h < progress;
    if (progress > 0.92) {
        use_b = true;
    }
    if (use_b) {
        return vec4<f32>(sample_b(ur).r, sample_b(ug).g, sample_b(ub).b, sample_b(ug).a);
    }
    return vec4<f32>(sample_a(ur).r, sample_a(ug).g, sample_a(ub).b, sample_a(ug).a);
}
