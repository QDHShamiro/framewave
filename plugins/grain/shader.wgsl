fn effect(uv: vec2<f32>) -> vec4<f32> {
    let c = sample(uv);
    let n = hash21(floor(uv * fw.size) + vec2<f32>(floor(fw.time * 24.0) * 17.0, 59.0)) - 0.5;
    return vec4<f32>(clamp(c.rgb + vec3<f32>(n * p_amount()) * c.a, vec3<f32>(0.0), vec3<f32>(c.a)), c.a);
}
