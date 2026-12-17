fn effect(uv: vec2<f32>) -> vec4<f32> {
    let t = fw.time * p_speed();
    let a = p_amount();
    let off = vec2<f32>(noise11(t), noise11(t + 37.0)) * a;
    let ang = noise11(t + 91.0) * p_rotation() * 0.0174533;
    let zoom = 1.0 + a * 2.2 + p_rotation() * 0.012;
    let asp = fw.size.x / fw.size.y;
    var c = uv - vec2<f32>(0.5);
    c.x = c.x * asp;
    c = vec2<f32>(c.x * cos(ang) - c.y * sin(ang), c.x * sin(ang) + c.y * cos(ang));
    c.x = c.x / asp;
    return sample(fw_mirror(c / zoom + vec2<f32>(0.5) + off));
}
