fn transition(uv: vec2<f32>, progress: f32) -> vec4<f32> {
    let a = p_angle() * 0.0174533;
    let dir = vec2<f32>(cos(a), sin(a));
    let d = dot(uv - vec2<f32>(0.5), dir) / (abs(dir.x) + abs(dir.y)) + 0.5;
    let s = p_softness();
    let edge = progress * (1.0 + s * 2.0) - s;
    let m = smoothstep(edge - s, edge + s, 1.0 - d);
    return mix(sample_a(uv), sample_b(uv), 1.0 - m);
}
