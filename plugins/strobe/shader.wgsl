fn effect(uv: vec2<f32>) -> vec4<f32> {
    let c = sample(uv);
    let col = vec3<f32>(p_r(), p_g(), p_b()) * c.a;
    return vec4<f32>(mix(c.rgb, col, p_intensity()), c.a);
}
