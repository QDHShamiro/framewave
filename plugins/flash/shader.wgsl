fn transition(uv: vec2<f32>, progress: f32) -> vec4<f32> {
    var base = sample_a(uv);
    if (progress >= 0.5) {
        base = sample_b(uv);
    }
    let w = pow(1.0 - abs(progress * 2.0 - 1.0), 0.7) * p_intensity();
    let col = vec4<f32>(p_r(), p_g(), p_b(), 1.0);
    return mix(base, col, w);
}
