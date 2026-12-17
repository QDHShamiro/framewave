fn ease_io(x: f32) -> f32 {
    if (x < 0.5) {
        return 4.0 * x * x * x;
    }
    return 1.0 - pow(-2.0 * x + 2.0, 3.0) / 2.0;
}

fn smear(uv: vec2<f32>, dir: vec2<f32>, amount: f32, use_b: bool) -> vec4<f32> {
    var acc = vec4<f32>(0.0);
    for (var i = 0; i < 16; i = i + 1) {
        let k = f32(i) / 15.0 - 0.5;
        let p = fw_mirror(uv + dir * k * amount);
        if (use_b) {
            acc = acc + sample_b(p);
        } else {
            acc = acc + sample_a(p);
        }
    }
    return acc / 16.0;
}

fn transition(uv: vec2<f32>, progress: f32) -> vec4<f32> {
    let a = p_angle() * 0.0174533;
    let dir = vec2<f32>(cos(a), sin(a));
    let e = ease_io(progress);
    let amount = sin(progress * 3.14159265) * p_blur();
    let ua = uv + dir * e;
    let ub = uv + dir * (e - 1.0);
    let ca = smear(ua, dir, amount, false);
    let cb = smear(ub, dir, amount, true);
    let m = smoothstep(0.45, 0.55, progress);
    return mix(ca, cb, m);
}
