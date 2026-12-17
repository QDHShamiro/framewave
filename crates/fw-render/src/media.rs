//! Decoders and image textures used by the renderer, with bounded memory:
//! one decoder per visible clip, dropped as soon as the clip is gone.

use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};

use anyhow::Result;
use fw_media::{HtmlRenderer, PixelFormat, VideoReader};

use crate::gpu::{Gpu, R8, RGBA, TexPool};
use crate::pipes::{Pipes, Res, bind_group, pass};

struct Slot {
    reader: VideoReader,
    planes: [wgpu::Texture; 3],
    used: u64,
}

#[derive(Default)]
pub struct MediaCache {
    slots: HashMap<String, Slot>,
    images: HashMap<(PathBuf, u32, u32), (wgpu::Texture, u64)>,
    html: HtmlRenderer,
    /// HTML frames on the GPU: (page, canvas, zoom bits, frame or MAX for a still page).
    html_tex: HashMap<HtmlKey, (wgpu::Texture, u64)>,
    html_still: HashSet<(PathBuf, (u32, u32), u64)>,
    frame: u64,
}

type HtmlKey = (PathBuf, (u32, u32), u64, u64);

impl MediaCache {
    pub fn begin_frame(&mut self) {
        self.frame += 1;
    }

    /// Drops decoders that were not used in this frame.
    pub fn end_frame(&mut self) {
        let f = self.frame;
        self.slots.retain(|_, s| s.used == f);
        if self.images.len() > 48 {
            self.images.retain(|_, (_, used)| *used + 300 > f);
        }
        if self.html_tex.len() > 8 {
            self.html_tex.retain(|_, (_, used)| *used == f);
        }
    }

    #[allow(clippy::too_many_arguments)]
    fn slot(
        &mut self,
        gpu: &Gpu,
        key: &str,
        path: &Path,
        w: u32,
        h: u32,
        fps: f64,
        dur: f64,
        src_t: f64,
    ) -> &mut Slot {
        let fits =
            |s: &Slot| s.reader.path() == path && s.reader.width == w && s.reader.height == h;
        if self.slots.get(key).is_some_and(|s| !fits(s)) {
            self.slots.remove(key);
        }
        if !self.slots.contains_key(key) {
            // Take over an idle decoder that is already at the right place:
            // back-to-back cuts of one file then play without a new seek.
            let frame = self.frame;
            let steal = self
                .slots
                .iter()
                .find(|(_, s)| {
                    s.used < frame
                        && fits(s)
                        && src_t >= s.reader.next_t() - 0.001
                        && src_t < s.reader.next_t() + 0.5
                })
                .map(|(k, _)| k.clone());
            let slot = match steal.and_then(|k| self.slots.remove(&k)) {
                Some(s) => s,
                None => Slot {
                    reader: VideoReader::new(path, w, h, fps, dur),
                    planes: [
                        gpu.texture(w, h, R8),
                        gpu.texture(w / 2, h / 2, R8),
                        gpu.texture(w / 2, h / 2, R8),
                    ],
                    used: 0,
                },
            };
            self.slots.insert(key.to_string(), slot);
        }
        let s = self.slots.get_mut(key).unwrap_or_else(|| unreachable!());
        s.used = self.frame;
        s
    }

    /// Starts a decoder early for a clip that begins soon.
    #[allow(clippy::too_many_arguments)]
    pub fn prefetch(
        &mut self,
        gpu: &Gpu,
        key: &str,
        path: &Path,
        w: u32,
        h: u32,
        fps: f64,
        dur: f64,
        src_t: f64,
    ) {
        let s = self.slot(gpu, key, path, w, h, fps, dur, src_t);
        let _ = s.reader.prefetch(src_t);
    }

    /// Decodes the frame at `src_t` and converts it to RGBA on the GPU.
    #[allow(clippy::too_many_arguments)]
    pub fn video(
        &mut self,
        gpu: &Gpu,
        pipes: &Pipes,
        pool: &mut TexPool,
        enc: &mut wgpu::CommandEncoder,
        key: &str,
        path: &Path,
        (w, h): (u32, u32),
        fps: f64,
        dur: f64,
        src_t: f64,
    ) -> Result<wgpu::Texture> {
        let s = self.slot(gpu, key, path, w, h, fps, dur, src_t);
        let f = s.reader.frame_at(src_t)?;
        debug_assert_eq!(f.format, PixelFormat::I420);
        let (ys, cs) = ((w * h) as usize, ((w / 2) * (h / 2)) as usize);
        gpu.upload(&s.planes[0], &f.data[..ys], w);
        gpu.upload(&s.planes[1], &f.data[ys..ys + cs], w / 2);
        gpu.upload(&s.planes[2], &f.data[ys + cs..ys + 2 * cs], w / 2);
        let out = pool.take(gpu, w, h, RGBA);
        let bg = bind_group(
            gpu,
            &pipes.yuv_layout,
            &[
                Res::Tex(&s.planes[0]),
                Res::Tex(&s.planes[1]),
                Res::Tex(&s.planes[2]),
                Res::Samp(&pipes.sampler),
            ],
        );
        pass(enc, &out, &pipes.yuv, &bg, None);
        Ok(out)
    }

    /// A still image (or one video frame) as a premultiplied texture.
    pub fn image(&mut self, gpu: &Gpu, path: &Path, w: u32, h: u32) -> Result<wgpu::Texture> {
        let key = (path.to_path_buf(), w, h);
        if let Some((t, used)) = self.images.get_mut(&key) {
            *used = self.frame;
            return Ok(t.clone());
        }
        let mut f = fw_media::decode_image(path, w, h, 0.0)?;
        for px in f.data.as_chunks_mut::<4>().0 {
            let a = px[3] as u32;
            if a < 255 {
                for c in &mut px[..3] {
                    *c = ((*c as u32 * a + 127) / 255) as u8;
                }
            }
        }
        let tex = gpu.texture(w, h, RGBA);
        gpu.upload(&tex, &f.data, w * 4);
        self.images.insert(key, (tex.clone(), self.frame));
        Ok(tex)
    }

    /// Frame of an HTML page at clip time `t` (see [`fw_media::html`]).
    #[allow(clippy::too_many_arguments)]
    pub fn html(
        &mut self,
        gpu: &Gpu,
        project_dir: &Path,
        page: &Path,
        canvas: (u32, u32),
        zoom: f64,
        fps: f64,
        t: f64,
    ) -> Result<wgpu::Texture> {
        let page_key = (
            page.to_path_buf(),
            canvas,
            zoom.to_bits() ^ fw_media::html::stamp(page),
        );
        let idx = if self.html_still.contains(&page_key) {
            u64::MAX
        } else {
            (t.max(0.0) * fps.max(1.0)).round() as u64
        };
        let key = (page_key.0.clone(), canvas, page_key.2, idx);
        if let Some((tex, used)) = self.html_tex.get_mut(&key) {
            *used = self.frame;
            return Ok(tex.clone());
        }
        let f = self.html.frame(project_dir, page, canvas, zoom, fps, t)?;
        let tex = gpu.texture(f.width, f.height, RGBA);
        gpu.upload(&tex, &f.rgba, f.width * 4);
        let key = if f.still {
            self.html_still.insert(page_key);
            (key.0, canvas, key.2, u64::MAX)
        } else {
            key
        };
        self.html_tex.insert(key, (tex.clone(), self.frame));
        Ok(tex)
    }

    pub fn decoders(&self) -> usize {
        self.slots.len()
    }

    pub fn seeks(&self) -> u64 {
        self.slots.values().map(|s| s.reader.seeks).sum()
    }
}
