// Signed distance to the shape in pixels (negative inside), then a soft step.
fn effect(uv: vec2<f32>) -> vec4<f32> {
    let c = sample(uv);
    let p = (uv - vec2<f32>(p_x(), p_y())) * fw.size;
    let half = max(vec2<f32>(p_width(), p_height()) * fw.size * 0.5, vec2<f32>(0.5));
    var d: f32;
    if (p_shape() >= 0.5) {
        // Ellipse: scale to a unit circle, then back to pixels.
        let q = p / half;
        d = (length(q) - 1.0) * min(half.x, half.y);
    } else {
        let r = clamp(p_round(), 0.0, 1.0) * min(half.x, half.y);
        let q = abs(p) - half + vec2<f32>(r);
        d = length(max(q, vec2<f32>(0.0))) + min(max(q.x, q.y), 0.0) - r;
    }
    let f = max(p_feather() * min(fw.size.x, fw.size.y), 1.0);
    var m = 1.0 - smoothstep(-f * 0.5, f * 0.5, d);
    if (p_invert() >= 0.5) {
        m = 1.0 - m;
    }
    return c * m;
}
