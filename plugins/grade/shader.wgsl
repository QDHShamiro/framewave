fn effect(uv: vec2<f32>) -> vec4<f32> {
    let c = sample(uv);
    if (c.a <= 0.0001) {
        return c;
    }
    var rgb = c.rgb / c.a;
    rgb = rgb * exp2(p_exposure());
    rgb = (rgb - vec3<f32>(0.5)) * p_contrast() + vec3<f32>(0.5);
    let l = luma(rgb);
    rgb = mix(vec3<f32>(l), rgb, p_saturation());
    let t = p_temperature();
    rgb = rgb * vec3<f32>(1.0 + t * 0.12, 1.0, 1.0 - t * 0.12);
    let d = distance(uv, vec2<f32>(0.5));
    rgb = rgb * (1.0 - p_vignette() * smoothstep(0.3, 0.85, d));
    return vec4<f32>(clamp(rgb, vec3<f32>(0.0), vec3<f32>(1.0)) * c.a, c.a);
}
