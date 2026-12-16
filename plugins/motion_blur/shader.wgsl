fn effect(uv: vec2<f32>) -> vec4<f32> {
    let a = p_angle() * 0.0174533;
    let dir = vec2<f32>(cos(a), sin(a)) * p_length() * px();
    var acc = vec4<f32>(0.0);
    for (var i = 0; i < 16; i = i + 1) {
        let k = f32(i) / 15.0 - 0.5;
        acc = acc + sample(uv + dir * k);
    }
    return acc / 16.0;
}
