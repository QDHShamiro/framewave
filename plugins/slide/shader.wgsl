fn transition(uv: vec2<f32>, progress: f32) -> vec4<f32> {
    let a = p_angle() * 0.0174533;
    let dir = vec2<f32>(cos(a), sin(a));
    let e = 1.0 - pow(1.0 - progress, 3.0);
    let ua = uv + dir * e;
    let ub = uv + dir * (e - 1.0);
    let in_a = all(ua >= vec2<f32>(0.0)) && all(ua <= vec2<f32>(1.0));
    if (in_a) {
        return sample_a(ua);
    }
    return sample_b(fw_mirror(ub));
}
