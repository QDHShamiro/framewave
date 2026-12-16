fn effect(uv: vec2<f32>) -> vec4<f32> {
    let c = vec2<f32>(p_x(), p_y());
    let d = uv - c;
    var acc = vec4<f32>(0.0);
    for (var i = 0; i < 16; i = i + 1) {
        let s = 1.0 - p_strength() * f32(i) / 15.0;
        acc = acc + sample(c + d * s);
    }
    return acc / 16.0;
}
