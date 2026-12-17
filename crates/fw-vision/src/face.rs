//! Face finder: YuNet (OpenCV Zoo, MIT) running on tract, all on the CPU.
//!
//! A picture is letterboxed into the detector input (scaled to fit, padded
//! right and bottom with black), handed in as BGR planes with values
//! 0..255, and the three stride heads (8, 16, 32) are decoded into boxes,
//! thinned out with NMS and mapped back to 0..1 source coordinates.

use std::sync::Arc;

use anyhow::{Context, Result, bail};
use serde::{Deserialize, Serialize};
use tract_onnx::prelude::*;

use crate::models;

/// Detector input size for normal use (width, height).
pub const DEFAULT_SIZE: (u32, u32) = (640, 384);
/// Smaller and about 4x faster; misses small faces.
pub const FAST_SIZE: (u32, u32) = (320, 192);
/// Faces below this confidence are dropped.
pub const MIN_SCORE: f32 = 0.7;
/// Boxes that overlap a better one by more than this are the same face.
pub const NMS_IOU: f32 = 0.3;
/// At most this many faces per picture.
pub const MAX_FACES: usize = 50;

const STRIDES: [u32; 3] = [8, 16, 32];
/// Output names, grouped as cls, obj, bbox, kps, each for strides 8, 16, 32.
const OUTPUTS: [&str; 12] = [
    "cls_8", "cls_16", "cls_32", "obj_8", "obj_16", "obj_32", "bbox_8", "bbox_16", "bbox_32",
    "kps_8", "kps_16", "kps_32",
];

/// A face in 0..1 source coordinates; `x`/`y` is the top-left corner.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct Face {
    pub x: f32,
    pub y: f32,
    pub w: f32,
    pub h: f32,
    /// Confidence, 0..1.
    pub score: f32,
    /// Right eye, left eye, nose tip, right and left mouth corner (x, y).
    pub landmarks: [[f32; 2]; 5],
}

impl Face {
    /// Centre of the box.
    pub fn center(&self) -> (f32, f32) {
        (self.x + self.w / 2.0, self.y + self.h / 2.0)
    }

    /// Overlap with `o`: intersection over union, 0..1.
    pub fn iou(&self, o: &Face) -> f32 {
        let iw = ((self.x + self.w).min(o.x + o.w) - self.x.max(o.x)).max(0.0);
        let ih = ((self.y + self.h).min(o.y + o.h) - self.y.max(o.y)).max(0.0);
        let inter = iw * ih;
        let union = self.w * self.h + o.w * o.h - inter;
        if union > 0.0 { inter / union } else { 0.0 }
    }
}

/// Where a source picture sits in the detector input: scaled to fit, top-left
/// aligned, the rest black.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Letterbox {
    /// Size of the scaled picture inside the input, in input pixels.
    pub content_w: u32,
    pub content_h: u32,
    /// Detector input size.
    pub input_w: u32,
    pub input_h: u32,
}

impl Letterbox {
    pub fn new(src_w: u32, src_h: u32, input_w: u32, input_h: u32) -> Letterbox {
        let scale =
            (input_w as f32 / src_w.max(1) as f32).min(input_h as f32 / src_h.max(1) as f32);
        let fit = |v: u32, max: u32| ((v as f32 * scale).round() as u32).clamp(1, max);
        Letterbox {
            content_w: fit(src_w, input_w),
            content_h: fit(src_h, input_h),
            input_w,
            input_h,
        }
    }

    /// Source point (0..1) to input pixels.
    pub fn to_input(&self, u: f32, v: f32) -> (f32, f32) {
        (u * self.content_w as f32, v * self.content_h as f32)
    }

    /// Input pixels to source point (0..1).
    pub fn to_source(&self, x: f32, y: f32) -> (f32, f32) {
        (x / self.content_w as f32, y / self.content_h as f32)
    }

    /// A face found in input pixels, in source coordinates and clamped to
    /// the picture. Faces centred in the black padding are dropped.
    pub fn face_to_source(&self, f: &Face) -> Option<Face> {
        let (cx, cy) = self.to_source(f.x + f.w / 2.0, f.y + f.h / 2.0);
        if !(0.0..1.0).contains(&cx) || !(0.0..1.0).contains(&cy) {
            return None;
        }
        let (x0, y0) = self.to_source(f.x, f.y);
        let (x1, y1) = self.to_source(f.x + f.w, f.y + f.h);
        let (x0, y0, x1, y1) = (x0.max(0.0), y0.max(0.0), x1.min(1.0), y1.min(1.0));
        Some(Face {
            x: x0,
            y: y0,
            w: x1 - x0,
            h: y1 - y0,
            score: f.score,
            landmarks: f.landmarks.map(|[x, y]| {
                let (u, v) = self.to_source(x, y);
                [u.clamp(0.0, 1.0), v.clamp(0.0, 1.0)]
            }),
        })
    }
}

/// YuNet on tract. Build it once per input size and reuse it: the optimised
/// plan and the input buffer live as long as the detector.
#[derive(Debug)]
pub struct FaceDetector {
    state: TypedSimpleState,
    input: Arc<Tensor>,
    /// Plan output index of each name in [`OUTPUTS`].
    order: [usize; 12],
    width: u32,
    height: u32,
    /// Faces below this confidence are dropped (default [`MIN_SCORE`]).
    pub min_score: f32,
}

impl FaceDetector {
    /// Loads the verified face model (`framewave setup face`) and plans it
    /// for a `width` x `height` input (multiples of 32).
    pub fn new(width: u32, height: u32) -> Result<FaceDetector> {
        if width == 0 || height == 0 || !width.is_multiple_of(32) || !height.is_multiple_of(32) {
            bail!(
                "face detector size {width}x{height}: both sides must be multiples of 32, like 640x384"
            );
        }
        let bytes = models::load("face")?;
        let shape = [1, 3, height as usize, width as usize];
        let plan = tract_onnx::onnx()
            .model_for_read(&mut &bytes[..])
            .and_then(|m| m.with_input_fact(0, f32::fact(shape).into()))
            .and_then(|m| m.into_optimized())
            .and_then(|m| m.into_runnable())
            .context("cannot load the face model: run `framewave setup face --force`")?;
        let model = plan.model();
        let outlets = model.output_outlets()?;
        let mut order = [0; 12];
        for (slot, name) in order.iter_mut().zip(OUTPUTS) {
            *slot = outlets
                .iter()
                .position(|o| model.outlet_label(*o) == Some(name))
                .with_context(|| format!("the face model has no output {name}; it is not YuNet"))?;
        }
        Ok(FaceDetector {
            state: plan.spawn()?,
            input: Arc::new(Tensor::zero::<f32>(&shape)?),
            order,
            width,
            height,
            min_score: MIN_SCORE,
        })
    }

    /// Input size (width, height).
    pub fn size(&self) -> (u32, u32) {
        (self.width, self.height)
    }

    /// Faces in an RGBA picture (alpha is ignored), best first. The picture
    /// is scaled bilinearly, so hand in one near the detector size.
    pub fn detect(&mut self, rgba: &[u8], w: u32, h: u32) -> Result<Vec<Face>> {
        if w == 0 || h == 0 || rgba.len() != w as usize * h as usize * 4 {
            bail!(
                "detect needs {w}x{h} RGBA bytes ({} of them), got {}",
                w as usize * h as usize * 4,
                rgba.len()
            );
        }
        let lb = Letterbox::new(w, h, self.width, self.height);
        {
            let mut view = Arc::make_mut(&mut self.input).try_as_plain_ram_mut()?;
            fill_input(view.as_slice_mut::<f32>()?, rgba, w, h, &lb);
        }
        let out = self.state.run(tvec![self.input.clone().into_tvalue()])?;
        let floats = |k: usize| -> Result<&[f32]> {
            out[self.order[k]].try_as_plain_ram()?.as_slice::<f32>()
        };
        let mut heads = Vec::with_capacity(3);
        for (i, stride) in STRIDES.into_iter().enumerate() {
            heads.push(Head {
                stride,
                cls: floats(i)?,
                obj: floats(3 + i)?,
                bbox: floats(6 + i)?,
                kps: floats(9 + i)?,
            });
        }
        let found = decode(&heads, self.width, self.height, self.min_score)?;
        Ok(nms(found, NMS_IOU, MAX_FACES)
            .iter()
            .filter_map(|f| lb.face_to_source(f))
            .collect())
    }
}

/// Raw model output of one stride, row-major over its grid: `cls` and `obj`
/// one value per cell, `bbox` four, `kps` ten.
#[derive(Debug, Clone, Copy)]
pub struct Head<'a> {
    pub stride: u32,
    pub cls: &'a [f32],
    pub obj: &'a [f32],
    pub bbox: &'a [f32],
    pub kps: &'a [f32],
}

/// Faces in input pixels from the stride heads of a `width` x `height`
/// input (as OpenCV's FaceDetectorYN decodes them), before NMS.
pub fn decode(heads: &[Head], width: u32, height: u32, min_score: f32) -> Result<Vec<Face>> {
    let mut faces = Vec::new();
    for hd in heads {
        let cols = (width / hd.stride) as usize;
        let n = cols * (height / hd.stride) as usize;
        if hd.cls.len() != n
            || hd.obj.len() != n
            || hd.bbox.len() != 4 * n
            || hd.kps.len() != 10 * n
        {
            bail!(
                "face model output for stride {} does not fit a {width}x{height} input",
                hd.stride
            );
        }
        let s = hd.stride as f32;
        for idx in 0..n {
            let score = (hd.cls[idx].clamp(0.0, 1.0) * hd.obj[idx].clamp(0.0, 1.0)).sqrt();
            if score < min_score {
                continue;
            }
            let (r, c) = ((idx / cols) as f32, (idx % cols) as f32);
            let b = &hd.bbox[idx * 4..idx * 4 + 4];
            let (cx, cy) = ((c + b[0]) * s, (r + b[1]) * s);
            let (w, h) = (b[2].exp() * s, b[3].exp() * s);
            let k = &hd.kps[idx * 10..idx * 10 + 10];
            faces.push(Face {
                x: cx - w / 2.0,
                y: cy - h / 2.0,
                w,
                h,
                score,
                landmarks: std::array::from_fn(|i| [(k[2 * i] + c) * s, (k[2 * i + 1] + r) * s]),
            });
        }
    }
    Ok(faces)
}

/// Greedy non-maximum suppression: best first, dropping every box that
/// overlaps a kept one by more than `iou`; at most `max` are kept.
pub fn nms(mut faces: Vec<Face>, iou: f32, max: usize) -> Vec<Face> {
    faces.sort_by(|a, b| b.score.total_cmp(&a.score));
    let mut keep: Vec<Face> = Vec::new();
    for f in faces {
        if keep.len() == max {
            break;
        }
        if keep.iter().all(|k| k.iou(&f) <= iou) {
            keep.push(f);
        }
    }
    keep
}

/// Writes the letterboxed picture into `buf` as B, G, R planes (0..255).
fn fill_input(buf: &mut [f32], rgba: &[u8], w: u32, h: u32, lb: &Letterbox) {
    let (iw, plane) = (lb.input_w as usize, (lb.input_w * lb.input_h) as usize);
    let (w, h) = (w as usize, h as usize);
    let (cw, ch) = (lb.content_w as usize, lb.content_h as usize);
    buf.fill(0.0);
    let (sx, sy) = (w as f32 / cw as f32, h as f32 / ch as f32);
    let xs: Vec<_> = (0..cw)
        .map(|x| tap((x as f32 + 0.5) * sx - 0.5, w))
        .collect();
    for y in 0..ch {
        let (y0, y1, fy) = tap((y as f32 + 0.5) * sy - 0.5, h);
        let (top, bottom) = (
            &rgba[y0 * w * 4..(y0 + 1) * w * 4],
            &rgba[y1 * w * 4..(y1 + 1) * w * 4],
        );
        for (x, &(x0, x1, fx)) in xs.iter().enumerate() {
            for (plane_ix, ch_ix) in [(0, 2), (1, 1), (2, 0)] {
                let at = |row: &[u8], i: usize| row[i * 4 + ch_ix] as f32;
                let t = at(top, x0) + (at(top, x1) - at(top, x0)) * fx;
                let b = at(bottom, x0) + (at(bottom, x1) - at(bottom, x0)) * fx;
                buf[plane_ix * plane + y * iw + x] = t + (b - t) * fy;
            }
        }
    }
}

/// Bilinear tap: the two neighbours of position `p` in `0..n` and the weight
/// of the second.
fn tap(p: f32, n: usize) -> (usize, usize, f32) {
    let p = p.clamp(0.0, (n - 1) as f32);
    let i = p as usize;
    (i, (i + 1).min(n - 1), p - i as f32)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// One head's tensors: stride, cls, obj, bbox, kps.
    type RawHead = (u32, Vec<f32>, Vec<f32>, Vec<f32>, Vec<f32>);

    /// Heads for a 64x32 input with every cell empty.
    fn empty_heads() -> Vec<RawHead> {
        STRIDES
            .iter()
            .map(|&s| {
                let n = ((64 / s) * (32 / s)) as usize;
                (
                    s,
                    vec![0.0; n],
                    vec![0.0; n],
                    vec![0.0; 4 * n],
                    vec![0.0; 10 * n],
                )
            })
            .collect()
    }

    fn run(raw: &[RawHead]) -> Vec<Face> {
        let heads: Vec<Head> = raw
            .iter()
            .map(|(s, cls, obj, bbox, kps)| Head {
                stride: *s,
                cls,
                obj,
                bbox,
                kps,
            })
            .collect();
        decode(&heads, 64, 32, MIN_SCORE).unwrap()
    }

    fn face(x: f32, y: f32, w: f32, h: f32, score: f32) -> Face {
        Face {
            x,
            y,
            w,
            h,
            score,
            landmarks: [[0.0; 2]; 5],
        }
    }

    #[test]
    fn anchor_decodes_to_box_and_landmarks() {
        let mut raw = empty_heads();
        // Stride 8 grid is 8x4; cell row 1, column 2 is index 10.
        let (_, cls, obj, bbox, kps) = &mut raw[0];
        cls[10] = 0.9;
        obj[10] = 0.9;
        bbox[40..44].copy_from_slice(&[0.5, 0.5, 2f32.ln(), 3f32.ln()]);
        for (i, v) in kps[100..110].iter_mut().enumerate() {
            *v = i as f32 * 0.1;
        }
        let faces = run(&raw);
        assert_eq!(faces.len(), 1);
        let f = faces[0];
        assert!((f.score - 0.9).abs() < 1e-6);
        // Centre (20, 12), size 16x24.
        for (got, want) in [(f.x, 12.0), (f.y, 0.0), (f.w, 16.0), (f.h, 24.0)] {
            assert!((got - want).abs() < 1e-4, "{f:?}");
        }
        for (i, [x, y]) in f.landmarks.into_iter().enumerate() {
            assert!((x - (0.2 * i as f32 + 2.0) * 8.0).abs() < 1e-4, "{f:?}");
            assert!(
                (y - (0.2 * i as f32 + 0.1 + 1.0) * 8.0).abs() < 1e-4,
                "{f:?}"
            );
        }
    }

    #[test]
    fn scores_are_clamped_and_thresholded() {
        let mut raw = empty_heads();
        // sqrt(0.5 * 0.9) = 0.67: below 0.7.
        raw[1].1[0] = 0.5;
        raw[1].2[0] = 0.9;
        // Out-of-range values are clamped to 1: score 1.
        raw[2].1[1] = 1.3;
        raw[2].2[1] = 1.7;
        let faces = run(&raw);
        assert_eq!(faces.len(), 1);
        assert_eq!(faces[0].score, 1.0);
        // Stride 32, cell column 1, zero offsets: centre (32, 0), size 32x32.
        assert_eq!((faces[0].x, faces[0].y, faces[0].w), (16.0, -16.0, 32.0));
        let mut short = empty_heads();
        short[0].1.pop();
        let heads: Vec<Head> = short
            .iter()
            .map(|(s, cls, obj, bbox, kps)| Head {
                stride: *s,
                cls,
                obj,
                bbox,
                kps,
            })
            .collect();
        assert!(decode(&heads, 64, 32, MIN_SCORE).is_err());
    }

    #[test]
    fn nms_merges_overlaps_and_keeps_separate_faces() {
        let kept = nms(
            vec![
                face(10.0, 10.0, 20.0, 20.0, 0.8),
                face(12.0, 11.0, 20.0, 20.0, 0.95),
                face(60.0, 10.0, 20.0, 20.0, 0.75),
            ],
            NMS_IOU,
            MAX_FACES,
        );
        assert_eq!(kept.len(), 2);
        assert_eq!(kept[0].score, 0.95);
        assert_eq!(kept[1].x, 60.0);
        let many: Vec<Face> = (0..60)
            .map(|i| face(i as f32 * 30.0, 0.0, 20.0, 20.0, 0.9))
            .collect();
        assert_eq!(nms(many, NMS_IOU, MAX_FACES).len(), MAX_FACES);
    }

    #[test]
    fn letterbox_round_trips_for_common_shapes() {
        let (iw, ih) = DEFAULT_SIZE;
        for ((sw, sh), (cw, ch)) in [
            ((1920, 1080), (640, 360)),
            ((1080, 1920), (216, 384)),
            ((1440, 1080), (512, 384)),
        ] {
            let lb = Letterbox::new(sw, sh, iw, ih);
            assert_eq!((lb.content_w, lb.content_h), (cw, ch), "{sw}x{sh}");
            for (u, v) in [(0.0, 0.0), (0.25, 0.7), (0.5, 0.5), (0.99, 0.01)] {
                let (x, y) = lb.to_input(u, v);
                assert!(x <= cw as f32 && y <= ch as f32);
                let (u2, v2) = lb.to_source(x, y);
                assert!(
                    (u - u2).abs() < 1e-6 && (v - v2).abs() < 1e-6,
                    "{sw}x{sh}: {u},{v}"
                );
            }
            // A face in the middle of the picture maps to the middle.
            let (x, y) = lb.to_input(0.4, 0.4);
            let (w, h) = lb.to_input(0.2, 0.2);
            let f = lb.face_to_source(&face(x, y, w, h, 0.9)).unwrap();
            assert!((f.center().0 - 0.5).abs() < 1e-5 && (f.center().1 - 0.5).abs() < 1e-5);
        }
        // 9:16 leaves the right of the input black: a face there is noise.
        let lb = Letterbox::new(1080, 1920, iw, ih);
        assert!(
            lb.face_to_source(&face(400.0, 100.0, 40.0, 40.0, 0.9))
                .is_none()
        );
        // A face cut by the left edge is clamped to the picture.
        let f = lb
            .face_to_source(&face(-20.0, 100.0, 60.0, 40.0, 0.9))
            .unwrap();
        assert_eq!(f.x, 0.0);
        assert!((f.w - 40.0 / 216.0).abs() < 1e-6);
    }

    #[test]
    fn input_is_bgr_planes_with_black_padding() {
        // A red and a blue pixel fill the top half of a 32x32 input.
        let rgba = [255, 0, 0, 255, 0, 0, 255, 255];
        let lb = Letterbox::new(2, 1, 32, 32);
        assert_eq!((lb.content_w, lb.content_h), (32, 16));
        let mut buf = vec![-1.0; 3 * 32 * 32];
        fill_input(&mut buf, &rgba, 2, 1, &lb);
        let px = |plane: usize, x: usize, y: usize| buf[plane * 1024 + y * 32 + x];
        // Left edge is red: R plane (2) full, B plane (0) empty.
        assert_eq!((px(2, 0, 0), px(1, 0, 0), px(0, 0, 0)), (255.0, 0.0, 0.0));
        // Right edge is blue.
        assert_eq!((px(2, 31, 15), px(0, 31, 15)), (0.0, 255.0));
        // Below the picture: black padding.
        assert_eq!((px(0, 5, 20), px(1, 5, 31), px(2, 31, 16)), (0.0, 0.0, 0.0));
    }

    #[test]
    fn real_model_plans_both_sizes_and_sees_no_face_on_black() {
        if !models::is_present("face") {
            eprintln!("skipped: face model not installed (run `framewave setup face`)");
            return;
        }
        for (w, h) in [DEFAULT_SIZE, FAST_SIZE] {
            let mut d = FaceDetector::new(w, h).unwrap();
            assert_eq!(d.size(), (w, h));
            let black = vec![0u8; 320 * 180 * 4];
            for _ in 0..2 {
                assert!(d.detect(&black, 320, 180).unwrap().is_empty());
            }
            assert!(d.detect(&black, 320, 181).is_err());
        }
        assert!(FaceDetector::new(630, 384).is_err());
    }
}
