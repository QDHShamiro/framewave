fn effect(uv: vec2<f32>) -> vec4<f32> {
    let d = (uv - vec2<f32>(0.5)) * p_amount() * 2.0;
    let r = sample(fw_mirror(uv + d));
    let g = sample(uv);
    let b = sample(fw_mirror(uv - d));
    return vec4<f32>(r.r, g.g, b.b, max(max(r.a, g.a), b.a));
}
