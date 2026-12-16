fn transition(uv: vec2<f32>, progress: f32) -> vec4<f32> {
    return mix(sample_a(uv), sample_b(uv), smoothstep(0.0, 1.0, progress));
}
