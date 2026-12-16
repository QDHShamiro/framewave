fn bright(uv: vec2<f32>) -> vec3<f32> {
    let c = sample(uv);
    return c.rgb * smoothstep(p_threshold(), 1.0, luma(c.rgb));
}

fn effect(uv: vec2<f32>) -> vec4<f32> {
    let base = sample(uv);
    var acc = vec3<f32>(0.0);
    var total = 0.0;
    let r = p_radius() * px();
    for (var i = 0; i < 16; i = i + 1) {
        let a = f32(i) * 0.3926991;
        let dir = vec2<f32>(cos(a), sin(a));
        for (var j = 1; j <= 3; j = j + 1) {
            let d = f32(j) / 3.0;
            let w = 1.0 - d * 0.6;
            acc = acc + bright(uv + dir * r * d) * w;
            total = total + w;
        }
    }
    let g = acc / total * p_intensity();
    return vec4<f32>(base.rgb + g, max(base.a, clamp(luma(g), 0.0, 1.0)));
}
