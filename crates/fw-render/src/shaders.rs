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

/// Like COMPOSITE, but mixes with a copy of the canvas (`back`) using one of
/// the separable blend modes from the W3C compositing spec. The pass replaces
/// the target, so it writes the finished mix.
pub const BLEND: &str = r#"
struct C {
    canvas: vec2<f32>,
    size: vec2<f32>,
    center: vec2<f32>,
    rot: f32,
    opacity: f32,
    crop: vec4<f32>,
    mode: u32,
    pad0: u32,
    pad1: u32,
    pad2: u32,
};
@group(0) @binding(0) var<uniform> c: C;
@group(0) @binding(1) var tex: texture_2d<f32>;
@group(0) @binding(2) var samp: sampler;
@group(0) @binding(3) var back: texture_2d<f32>;

fn soft_d(b: f32) -> f32 {
    if (b <= 0.25) {
        return ((16.0 * b - 12.0) * b + 4.0) * b;
    }
    return sqrt(b);
}

fn mix1(m: u32, b: f32, s: f32) -> f32 {
    switch m {
        // overlay = hard light with the layers swapped
        case 0u: {
            if (b <= 0.5) { return 2.0 * s * b; }
            return 1.0 - 2.0 * (1.0 - s) * (1.0 - b);
        }
        case 1u: {
            if (s <= 0.5) { return b - (1.0 - 2.0 * s) * b * (1.0 - b); }
            return b + (2.0 * s - 1.0) * (soft_d(b) - b);
        }
        case 2u: {
            if (s <= 0.5) { return 2.0 * s * b; }
            return 1.0 - 2.0 * (1.0 - s) * (1.0 - b);
        }
        case 3u: { return min(b, s); }
        case 4u: { return max(b, s); }
        case 5u: { return abs(b - s); }
        case 6u: { return b + s - 2.0 * b * s; }
        case 7u: {
            if (b <= 0.0) { return 0.0; }
            if (s >= 1.0) { return 1.0; }
            return min(1.0, b / (1.0 - s));
        }
        default: {
            if (b >= 1.0) { return 1.0; }
            if (s <= 0.0) { return 0.0; }
            return 1.0 - min(1.0, (1.0 - b) / s);
        }
    }
}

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
    let src = textureSampleLevel(tex, samp, clamp(uv, vec2<f32>(0.0), vec2<f32>(1.0)), 0.0) * (c.opacity * cov);
    let dst = textureLoad(back, vec2<i32>(v.pos.xy), 0);
    let sa = src.a;
    let da = dst.a;
    if (sa <= 0.0001) {
        return dst;
    }
    let s = src.rgb / sa;
    var b = vec3<f32>(0.0);
    if (da > 0.0001) {
        b = clamp(dst.rgb / da, vec3<f32>(0.0), vec3<f32>(1.0));
    }
    let m = vec3<f32>(mix1(c.mode, b.r, s.r), mix1(c.mode, b.g, s.g), mix1(c.mode, b.b, s.b));
    let rgb = (1.0 - da) * src.rgb + (1.0 - sa) * dst.rgb + sa * da * m;
    return vec4<f32>(rgb, sa + da - sa * da);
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

/// Vector shape layer (`shape.rs` packs the uniform): signed distance
/// fields for the fill and the centred stroke, antialiased over one texture
/// pixel, with trim paths and dashes along the outline. Writes
/// premultiplied RGBA with the shape centred in the texture.
pub const SHAPE: &str = r#"
struct Shape {
    size: vec4<f32>,
    geo: vec4<f32>,
    line: vec4<f32>,
    path: vec4<f32>,
    dash: vec4<f32>,
    k0: vec4<f32>,
    k1: vec4<f32>,
    fill0: vec4<f32>,
    fill1: vec4<f32>,
    fill2: vec4<f32>,
    stroke0: vec4<f32>,
    stroke1: vec4<f32>,
    stroke2: vec4<f32>,
};
@group(0) @binding(0) var<uniform> sh: Shape;
const PI: f32 = 3.14159265;
const TAU: f32 = 6.28318531;

fn fmodp(x: f32, y: f32) -> f32 {
    return x - y * floor(x / y);
}

// Coverage at signed distance d (negative inside): a ramp one canvas pixel
// (line.w texture pixels) wide, widened and smoothed by the feather.
fn cover(d: f32) -> f32 {
    let f = sh.geo.w;
    let k = clamp(0.5 - d / (sh.line.w + f), 0.0, 1.0);
    return select(k, k * k * (3.0 - 2.0 * k), f > 0.0);
}

// Premultiplied colour of a packed paint at uv (0..1 across the box), the
// same as Paint::at.
fn paint(head: vec4<f32>, a: vec4<f32>, b: vec4<f32>, uv: vec2<f32>) -> vec4<f32> {
    var k = 0.0;
    if (head.x > 1.5) {
        k = clamp(length(uv - 0.5) * 2.0, 0.0, 1.0);
    } else if (head.x > 0.5) {
        let r = radians(head.y);
        let dir = vec2<f32>(cos(r), sin(r));
        let span = 0.5 * (abs(dir.x) + abs(dir.y));
        k = clamp(dot(uv - 0.5, dir) / max(span, 1e-6) * 0.5 + 0.5, 0.0, 1.0);
    }
    return mix(vec4<f32>(a.rgb * a.a, a.a), vec4<f32>(b.rgb * b.a, b.a), k);
}

// Rounded box with half size b and corner radius r (exact).
fn sd_box(p: vec2<f32>, b: vec2<f32>, r: f32) -> f32 {
    let q = abs(p) - b + r;
    return min(max(q.x, q.y), 0.0) + length(max(q, vec2<f32>(0.0))) - r;
}

// Ellipse with half axes ab: signed distance, then the cosine and sine of
// the nearest point's angle in the quarter of |p|. Steps along circles of
// curvature, exact for circles; those steps miss on a thin ellipse, which
// takes the slower search of ellipse_t instead.
fn sd_ellipse(p: vec2<f32>, ab: vec2<f32>) -> vec3<f32> {
    let q = abs(p);
    var t = vec2<f32>(0.70710678);
    if (max(ab.x, ab.y) > 16.0 * min(ab.x, ab.y)) {
        if (ab.x >= ab.y) {
            t = ellipse_t(q, ab);
        } else {
            t = ellipse_t(q.yx, ab.yx).yx;
        }
    } else {
        let c = ab.x * ab.x - ab.y * ab.y;
        for (var i = 0; i < 4; i = i + 1) {
            let ev = vec2<f32>(c, -c) * t * t * t / ab;
            let rl = length(ab * t - ev);
            let qv = q - ev;
            t = clamp((qv * rl / max(length(qv), 1e-6) + ev) / ab, vec2<f32>(0.0), vec2<f32>(1.0));
            t = t / max(length(t), 1e-6);
        }
    }
    let dist = length(q - ab * t);
    return vec3<f32>(select(dist, -dist, dot(q / ab, q / ab) < 1.0), t);
}

// Cosine and sine of the angle of the point nearest to q >= 0 on the
// ellipse with half axes e, e.x >= e.y: bisection on the root of Eberly's
// distance equation, exact however thin the ellipse is.
fn ellipse_t(q: vec2<f32>, e: vec2<f32>) -> vec2<f32> {
    let z = max(q, vec2<f32>(1e-6)) / e;
    let r = (e.x / e.y) * (e.x / e.y);
    var lo = z.y - 1.0;
    var hi = select(length(vec2<f32>(r * z.x, z.y)) - 1.0, 0.0, dot(z, z) < 1.0);
    var g = z;
    for (var i = 0; i < 64; i = i + 1) {
        let s = 0.5 * (lo + hi);
        g = vec2<f32>(r * z.x / (s + r), z.y / (s + 1.0));
        if (s == lo || s == hi) {
            break;
        }
        if (dot(g, g) > 1.0) {
            lo = s;
        } else {
            hi = s;
        }
    }
    return g;
}

// Position along a closed outline that starts at the top centre and runs
// clockwise, from the position sq along the quarter p lies in (ql = the
// length of a quarter).
fn unfold(p: vec2<f32>, sq: f32, ql: f32) -> f32 {
    if (p.y < 0.0) {
        return select(4.0 * ql - sq, sq, p.x >= 0.0);
    }
    return select(2.0 * ql + sq, 2.0 * ql - sq, p.x >= 0.0);
}

// Path length of the nearest outline point of a rounded box, from the top
// centre to the side centre of the quarter q = |p| lies in.
fn box_quarter(q: vec2<f32>, b: vec2<f32>, r: f32) -> f32 {
    let e = b - r;
    let o = q - e;
    if (o.x > 0.0 && o.y > 0.0) {
        return e.x + r * atan2(o.x, o.y);
    }
    if (o.y > 0.0 || (o.x <= 0.0 && b.y - q.y <= b.x - q.x)) {
        return min(q.x, e.x);
    }
    return e.x + r * 0.5 * PI + e.y - min(q.y, e.y);
}

// Star or regular polygon with one tip up (k0, k1 from shape.rs): signed
// distance and, when need_s, the path length from the top tip, clockwise.
fn star(p: vec2<f32>, need_s: bool) -> vec2<f32> {
    let rho = sh.geo.y;
    let an = PI / sh.geo.z;
    let ang = atan2(p.x, -p.y);
    let k = floor(ang / (2.0 * an) + 0.5);
    let bn = ang - k * 2.0 * an;
    let q = length(p) * vec2<f32>(cos(bn), abs(sin(bn)));
    let a = vec2<f32>(sh.k0.x, 0.0);
    let e = sh.k0.y * vec2<f32>(cos(an), sin(an)) - a;
    let ba = e * sh.k0.z;
    let pa = q - a * sh.k0.z;
    let h = clamp(dot(pa, ba) / max(dot(ba, ba), 1e-12), 0.0, 1.0);
    let dist = length(pa - ba * h);
    let d = select(dist, -dist, ba.x * pa.y - ba.y * pa.x > 0.0) - rho;
    if (!need_s) {
        return vec2<f32>(d, 0.0);
    }
    let run = dot(q - a, e) / max(sh.k1.y, 1e-6);
    var s = rho * clamp(atan2(pa.y, pa.x), 0.0, sh.k1.x);
    if (run >= sh.k0.w) {
        s = rho * sh.k1.x + min(run - sh.k0.w, sh.k1.y - sh.k0.w);
    }
    return vec2<f32>(d, k * 2.0 * sh.k1.z + select(-s, s, bn >= 0.0));
}

// Unit vector from the centre to the ellipse rim, turns round from the top.
fn rim_dir(b: vec2<f32>, turns: f32) -> vec2<f32> {
    let a = turns * TAU;
    return normalize(vec2<f32>(b.x * sin(a), -b.y * cos(a)));
}

// Distance from p to the ray from the centre along the unit vector r.
fn ray_dist(p: vec2<f32>, r: vec2<f32>) -> f32 {
    return length(p - r * max(dot(p, r), 0.0));
}

// Pie slice (k0, k1 from shape.rs): signed distance and, when need_s, the
// path length from the centre out along the start edge, round the arc and
// back in.
fn pie(p: vec2<f32>, b: vec2<f32>, need_s: bool) -> vec2<f32> {
    let el = sd_ellipse(p, b);
    let start = sh.k1.x;
    let len = sh.k1.y;
    var arc = 0.0;
    if (need_s) {
        arc = fmodp(unfold(p, atan2(el.y, el.z) / TAU, 0.25) - start, 1.0);
    }
    if (len >= 1.0) {
        return vec2<f32>(el.x, arc * sh.k0.z);
    }
    let r1 = rim_dir(b, start);
    let r2 = rim_dir(b, start + len);
    let d1 = ray_dist(p, r1);
    let d2 = ray_dist(p, r2);
    let inside = fmodp(atan2(p.x / b.x, -p.y / b.y) / TAU - start, 1.0) < len;
    let d = max(el.x, select(min(d1, d2), -min(d1, d2), inside));
    var s = 0.0;
    if (need_s) {
        if (abs(el.x) <= min(d1, d2)) {
            let last = select(len, 0.0, arc > 0.5 + 0.5 * len);
            s = sh.k0.x + select(last, arc, arc <= len) * sh.k0.z;
        } else if (d1 <= d2) {
            s = clamp(dot(p, r1), 0.0, sh.k0.x);
        } else {
            s = sh.k0.x + len * sh.k0.z + sh.k0.y - clamp(dot(p, r2), 0.0, sh.k0.y);
        }
    }
    return vec2<f32>(d, s);
}

// Stroke coverage along the outline at path length s: the trim window
// with butt ends, then the dashes.
fn along(s: f32) -> f32 {
    let per = max(sh.path.x, 1e-3);
    let r = fmodp(s / per - sh.path.y, 1.0);
    var c = 1.0;
    if (sh.path.w > 0.5) {
        let len = sh.path.z;
        c = cover(select(min(r - len, 1.0 - r), -min(r, len - r), r < len) * per);
    }
    if (sh.dash.z > 0.5) {
        let on = sh.dash.x;
        let period = on + sh.dash.y;
        let x = fmodp(r * per, period);
        c = c * cover(select(min(x - on, period - x), -min(x, on - x), x < on));
    }
    return c;
}

@fragment fn fs(v: VOut) -> @location(0) vec4<f32> {
    let p = v.pos.xy - 0.5 * sh.size.xy;
    let b = max(sh.size.zw, vec2<f32>(1e-3));
    let kind = i32(sh.geo.x + 0.5);
    let hw = 0.5 * sh.line.x;
    let need_s = sh.line.z > 0.5 && (sh.path.w > 0.5 || sh.dash.z > 0.5);
    var d = 0.0;
    var ds = 0.0;
    var s = 0.0;
    var pb = b;
    if (kind == 0) {
        let r = sh.geo.y;
        d = sd_box(p, b, r);
        // Sharp corners keep a sharp outer stroke edge.
        ds = select(abs(d) - hw, max(-d - hw, sd_box(p, b + hw, 0.0)), r <= 0.0);
        if (need_s) {
            s = unfold(p, box_quarter(abs(p), b, r), 0.25 * sh.path.x);
        }
    } else if (kind == 1) {
        let el = sd_ellipse(p, b);
        d = el.x;
        ds = abs(d) - hw;
        if (need_s) {
            s = unfold(p, atan2(el.y, el.z) / TAU, 0.25) * sh.path.x;
        }
    } else if (kind == 2) {
        // A line is all stroke: a bar across the box with butt ends.
        ds = sd_box(p, vec2<f32>(b.x, hw), 0.0);
        s = p.x + b.x;
        pb.y = max(b.y, hw);
    } else {
        var ss = vec2<f32>(0.0);
        if (kind == 5) {
            ss = pie(p, b, need_s);
        } else {
            ss = star(p, need_s);
        }
        d = ss.x;
        ds = abs(d) - hw;
        s = ss.y;
    }
    let uv = (p + pb) / (2.0 * pb);
    var col = vec4<f32>(0.0);
    if (sh.line.z > 0.5) {
        var c = cover(ds);
        if (need_s) {
            c = c * along(s);
        }
        col = paint(sh.stroke0, sh.stroke1, sh.stroke2, uv) * c;
    }
    if (sh.line.y > 0.5) {
        let f = paint(sh.fill0, sh.fill1, sh.fill2, uv) * cover(d);
        col = col + f * (1.0 - col.a);
    }
    return col;
}
"#;
