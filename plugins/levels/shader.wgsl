// Levels. The gains work in linear light, so a white balance change keeps
// greys grey at every brightness. Then black and white point, gamma and
// saturation in display (sRGB) values.
fn to_linear(c: vec3<f32>) -> vec3<f32> {
    let lo = c / 12.92;
    let hi = pow((c + vec3<f32>(0.055)) / 1.055, vec3<f32>(2.4));
    return select(hi, lo, c <= vec3<f32>(0.04045));
}

fn to_srgb(c: vec3<f32>) -> vec3<f32> {
    let lo = c * 12.92;
    let hi = 1.055 * pow(c, vec3<f32>(1.0 / 2.4)) - vec3<f32>(0.055);
    return select(hi, lo, c <= vec3<f32>(0.0031308));
}

fn effect(uv: vec2<f32>) -> vec4<f32> {
    let c = sample(uv);
    if (c.a <= 0.0001) {
        return c;
    }
    let one = vec3<f32>(1.0);
    var rgb = clamp(c.rgb / c.a, vec3<f32>(0.0), one);
    let gain = vec3<f32>(p_red(), p_green(), p_blue());
    rgb = to_srgb(clamp(to_linear(rgb) * gain, vec3<f32>(0.0), one));
    let span = max(p_white() - p_black(), 0.001);
    rgb = clamp((rgb - vec3<f32>(p_black())) / span, vec3<f32>(0.0), one);
    rgb = pow(rgb, vec3<f32>(1.0 / max(p_gamma(), 0.01)));
    rgb = mix(vec3<f32>(luma(rgb)), rgb, p_saturation());
    return vec4<f32>(clamp(rgb, vec3<f32>(0.0), one) * c.a, c.a);
}
