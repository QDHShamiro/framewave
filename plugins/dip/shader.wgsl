fn transition(uv: vec2<f32>, progress: f32) -> vec4<f32> {
    let col = vec4<f32>(p_r(), p_g(), p_b(), 1.0);
    if (progress < 0.5) {
        return mix(sample_a(uv), col, smoothstep(0.0, 0.5, progress));
    }
    return mix(col, sample_b(uv), smoothstep(0.5, 1.0, progress));
}
