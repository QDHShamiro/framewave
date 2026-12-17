fn radial(uv: vec2<f32>, scale: f32, blur: f32, use_b: bool) -> vec4<f32> {
    let c = vec2<f32>(0.5);
    var acc = vec4<f32>(0.0);
    for (var i = 0; i < 12; i = i + 1) {
        let s = scale * (1.0 - blur * f32(i) / 11.0);
        let p = fw_mirror(c + (uv - c) / s);
        if (use_b) {
            acc = acc + sample_b(p);
        } else {
            acc = acc + sample_a(p);
        }
    }
    return acc / 12.0;
}

fn transition(uv: vec2<f32>, progress: f32) -> vec4<f32> {
    let k = p_strength();
    let blur = sin(progress * 3.14159265) * 0.25 * k;
    if (progress < 0.5) {
        let s = 1.0 + pow(progress * 2.0, 2.0) * 2.0 * k;
        return radial(uv, s, blur, false);
    }
    let s = 1.0 + pow((1.0 - progress) * 2.0, 2.0) * 0.6 * k;
    return radial(uv, 1.0 / s, -blur, true);
}
