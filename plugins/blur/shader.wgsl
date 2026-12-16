fn effect(uv: vec2<f32>) -> vec4<f32> {
    let r = p_radius();
    if (r < 0.5) {
        return sample(uv);
    }
    var acc = vec4<f32>(0.0);
    let n = 48;
    for (var i = 0; i < n; i = i + 1) {
        let fi = f32(i) + 0.5;
        let rad = sqrt(fi / f32(n)) * r;
        let a = fi * 2.3999632;
        acc = acc + sample(uv + vec2<f32>(cos(a), sin(a)) * rad * px());
    }
    return acc / f32(n);
}
