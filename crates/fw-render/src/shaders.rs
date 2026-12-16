//! Built-in WGSL passes. Plugin shaders live in `plugins/`.

pub const VS: &str = r#"
struct VOut { @builtin(position) pos: vec4<f32>, @location(0) uv: vec2<f32> };
@vertex fn vs(@builtin(vertex_index) i: u32) -> VOut {
    let x = f32((i << 1u) & 2u);
    let y = f32(i & 2u);
    var o: VOut;
    o.pos = vec4<f32>(x * 2.0 - 1.0, 1.0 - y * 2.0, 0.0, 1.0);
    o.uv = vec2<f32>(x, y);
    return o;
}
"#;

/// Y, U, V planes (BT.709 limited range) to premultiplied RGBA.
pub const YUV: &str = r#"
@group(0) @binding(0) var ty: texture_2d<f32>;
@group(0) @binding(1) var tu: texture_2d<f32>;
@group(0) @binding(2) var tv: texture_2d<f32>;
@group(0) @binding(3) var samp: sampler;
@fragment fn fs(v: VOut) -> @location(0) vec4<f32> {
    let y = (textureSampleLevel(ty, samp, v.uv, 0.0).r - 0.0627451) * 1.1643836;
    let u = (textureSampleLevel(tu, samp, v.uv, 0.0).r - 0.5019608) * 1.1383929;
    let w = (textureSampleLevel(tv, samp, v.uv, 0.0).r - 0.5019608) * 1.1383929;
    let rgb = vec3<f32>(y + 1.5748 * w, y - 0.1873 * u - 0.4681 * w, y + 1.8556 * u);
    return vec4<f32>(clamp(rgb, vec3<f32>(0.0), vec3<f32>(1.0)), 1.0);
}
"#;

/// Draws a layer onto the canvas: position, size, rotation, opacity, crop,
/// anti-aliased edges. Blending is done by the pipeline's blend state.
pub const COMPOSITE: &str = r#"
struct C {
    canvas: vec2<f32>,
    size: vec2<f32>,
    center: vec2<f32>,
    rot: f32,
    opacity: f32,
    crop: vec4<f32>,
};
@group(0) @binding(0) var<uniform> c: C;
@group(0) @binding(1) var tex: texture_2d<f32>;
@group(0) @binding(2) var samp: sampler;
@fragment fn fs(v: VOut) -> @location(0) vec4<f32> {
    let d = v.pos.xy - c.center;
    let cs = cos(c.rot);
    let sn = sin(c.rot);
    let l = vec2<f32>(d.x * cs + d.y * sn, -d.x * sn + d.y * cs);
    let uv = l / c.size + vec2<f32>(0.5);
    let lo = c.crop.xy;
    let hi = vec2<f32>(1.0) - c.crop.zw;
    let e = min(uv - lo, hi - uv) * c.size;
    let cov = clamp(min(e.x, e.y) + 0.5, 0.0, 1.0);
    if (cov <= 0.0) {
        discard;
    }
    let col = textureSampleLevel(tex, samp, clamp(uv, vec2<f32>(0.0), vec2<f32>(1.0)), 0.0);
    return col * (c.opacity * cov);
}
"#;

/// Packs the RGBA canvas into one I420 image (Y rows, then U, then V)
/// in an R8 texture of size w x h*3/2, ready for the encoder.
pub const PACK: &str = r#"
struct P { w: u32, h: u32, pad0: u32, pad1: u32 };
@group(0) @binding(0) var<uniform> p: P;
@group(0) @binding(1) var tex: texture_2d<f32>;
@group(0) @binding(2) var samp: sampler;
fn luma709(c: vec3<f32>) -> f32 { return dot(c, vec3<f32>(0.2126, 0.7152, 0.0722)); }
@fragment fn fs(v: VOut) -> @location(0) vec4<f32> {
    let x = u32(v.pos.x);
    let y = u32(v.pos.y);
    if (y < p.h) {
        let c = textureLoad(tex, vec2<i32>(i32(x), i32(y)), 0).rgb;
        return vec4<f32>(0.0627451 + 0.8588235 * luma709(c), 0.0, 0.0, 1.0);
    }
    var k = (y - p.h) * p.w + x;
    let q = p.w * p.h / 4u;
    var is_v = false;
    if (k >= q) {
        k = k - q;
        is_v = true;
    }
    let cw = p.w / 2u;
    let cy = k / cw;
    let cx = k - cy * cw;
    let uv = vec2<f32>((f32(cx) * 2.0 + 1.0) / f32(p.w), (f32(cy) * 2.0 + 1.0) / f32(p.h));
    let c = textureSampleLevel(tex, samp, uv, 0.0).rgb;
    let l = luma709(c);
    var o = 0.5019608 + 0.8784314 * (c.b - l) / 1.8556;
    if (is_v) {
        o = 0.5019608 + 0.8784314 * (c.r - l) / 1.5748;
    }
    return vec4<f32>(o, 0.0, 0.0, 1.0);
}
"#;
