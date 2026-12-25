//! The compositor: turns a project and a time into a frame on the GPU.

use std::collections::BTreeSet;
use std::hash::{DefaultHasher, Hash, Hasher};
use std::path::{Path, PathBuf};

use anyhow::Result;
use fw_core::{Blend, Clip, ClipKind, Fit, Project, Track, TrackKind, parse_color};
use fw_plugins::{PluginKind, Registry};

use crate::beat::BeatGrid;
use crate::gpu::{Arena, Gpu, R8, RGBA, TexPool};
use crate::lru::Lru;
use crate::media::MediaCache;
use crate::pipes::{ACC, Pipes, Res, bind_group, clear, pass};
use crate::shape;
use crate::shutter::{self, Place, fade};
use crate::text::{Fonts, glyph_looks, hash_looks, rasterize};

/// Text images kept on the GPU, by count and bytes. The ones shown longest
/// ago go first, so still titles stay while moving letters (a wave cycles
/// through 96 looks) come and go.
const TEXT_CACHE: (usize, u64) = (256, 256 << 20);

#[derive(Debug, Clone)]
pub struct RenderOptions {
    /// Canvas scale: 1 = full size, 0.5 = half size preview.
    pub scale: f64,
    /// Use 540p proxies when they exist (preview only).
    pub proxies: bool,
    /// Start decoders for clips that begin within this many seconds.
    pub lookahead: f64,
}

impl Default for RenderOptions {
    fn default() -> Self {
        RenderOptions {
            scale: 1.0,
            proxies: false,
            lookahead: 1.0,
        }
    }
}

struct Layer {
    tex: wgpu::Texture,
    /// Size on the canvas before the clip's own scale, in canvas pixels.
    size: (f64, f64),
}

pub struct Renderer {
    pub gpu: Gpu,
    pipes: Pipes,
    pool: TexPool,
    arena: Arena,
    media: MediaCache,
    fonts: Fonts,
    texts: Lru<(wgpu::Texture, f64)>,
    pub registry: Registry,
    pub base: PathBuf,
    pub opts: RenderOptions,
    /// Problems found while rendering (missing plugin, unreadable file...).
    pub warnings: BTreeSet<String>,
    canvas: (u32, u32),
    /// Project size and frame rate (HTML pages are laid out at this size).
    layout: (u32, u32, f64),
    /// Motion blur of the project being drawn: on, shutter seconds, max samples.
    blur: (bool, f64, u32),
    /// Beat markers of the project being drawn, for `fw.beat` and `fw.bar`.
    beats: BeatGrid,
}

fn even(v: f64) -> u32 {
    ((v.round() as u32).max(2) + 1) & !1
}

fn seed(id: &str) -> f32 {
    let mut h = DefaultHasher::new();
    id.hash(&mut h);
    (h.finish() % 10_000) as f32 / 100.0
}

/// The `fw` uniform every plugin gets at timeline time `t`: size, clip
/// time, progress, length, seed and the beat and bar phase.
fn fw_uniform(sz: wgpu::Extent3d, c: &Clip, t: f64, beats: &BeatGrid) -> [f32; 8] {
    let local = t - c.start;
    let prog = if c.duration > 0.0 {
        (local / c.duration) as f32
    } else {
        0.0
    };
    [
        sz.width as f32,
        sz.height as f32,
        local as f32,
        prog,
        c.duration as f32,
        seed(&c.id),
        beats.beat(t),
        beats.bar(t),
    ]
}

/// Uniform of the composite and blend shaders: target size, layer size,
/// centre, rotation, opacity and crop.
fn comp_uniform(
    ts: wgpu::Extent3d,
    size: [f64; 2],
    center: [f64; 2],
    rot: f64,
    opacity: f64,
    crop: [f64; 4],
) -> [f32; 12] {
    [
        ts.width as f32,
        ts.height as f32,
        size[0] as f32,
        size[1] as f32,
        center[0] as f32,
        center[1] as f32,
        rot as f32,
        opacity.clamp(0.0, 1.0) as f32,
        crop[0] as f32,
        crop[1] as f32,
        crop[2] as f32,
        crop[3] as f32,
    ]
}

fn premul(c: [f32; 4]) -> [f64; 4] {
    let a = c[3] as f64;
    [c[0] as f64 * a, c[1] as f64 * a, c[2] as f64 * a, a]
}

fn fit_size(fit: Fit, (nw, nh): (f64, f64), (cw, ch): (f64, f64), s: f64) -> (f64, f64) {
    match fit {
        Fit::Contain => {
            let k = (cw / nw).min(ch / nh);
            (nw * k, nh * k)
        }
        Fit::Cover => {
            let k = (cw / nw).max(ch / nh);
            (nw * k, nh * k)
        }
        Fit::Stretch => (cw, ch),
        Fit::None => (nw * s, nh * s),
    }
}

impl Renderer {
    /// `base` is the project folder (for relative paths and `plugins/`).
    pub fn new(base: &Path, opts: RenderOptions) -> Result<Renderer> {
        let gpu = Gpu::new()?;
        let pipes = Pipes::new(&gpu);
        Ok(Renderer {
            gpu,
            pipes,
            pool: TexPool::default(),
            arena: Arena::default(),
            media: MediaCache::default(),
            fonts: Fonts::default(),
            texts: Lru::new(TEXT_CACHE.0, TEXT_CACHE.1),
            registry: Registry::load(&[base.join("plugins")]),
            base: base.to_path_buf(),
            opts,
            warnings: BTreeSet::new(),
            canvas: (2, 2),
            layout: (2, 2, 30.0),
            blur: (false, 0.0, 0),
            beats: BeatGrid::default(),
        })
    }

    /// Re-reads all plugin folders (hot reload).
    pub fn reload_plugins(&mut self) {
        self.registry = Registry::load(&[self.base.join("plugins")]);
    }

    pub fn canvas_size(&self, p: &Project) -> (u32, u32) {
        let s = self.opts.scale;
        (
            even(p.settings.width as f64 * s),
            even(p.settings.height as f64 * s),
        )
    }

    pub fn decoders(&self) -> usize {
        self.media.decoders()
    }

    /// Renders the frame at `t` and returns the canvas texture (RGBA).
    pub fn render(&mut self, p: &Project, t: f64) -> Result<wgpu::Texture> {
        let mut enc = self.gpu.device.create_command_encoder(&Default::default());
        let canvas = self.render_into(&mut enc, p, t)?;
        self.submit(enc);
        Ok(canvas)
    }

    fn submit(&mut self, enc: wgpu::CommandEncoder) {
        self.arena.flush(&self.gpu);
        self.gpu.queue.submit([enc.finish()]);
        self.pool.end_frame();
        self.media.end_frame();
    }

    fn render_into(
        &mut self,
        enc: &mut wgpu::CommandEncoder,
        p: &Project,
        t: f64,
    ) -> Result<wgpu::Texture> {
        self.media.begin_frame();
        self.canvas = self.canvas_size(p);
        self.layout = (
            p.settings.width.max(2),
            p.settings.height.max(2),
            p.settings.fps,
        );
        let mb = &p.settings.motion_blur;
        let open = fw_core::MotionBlur {
            on: true,
            ..mb.clone()
        };
        self.blur = (mb.on, open.shutter(p.settings.fps), mb.samples);
        self.beats = BeatGrid::new(&p.markers);
        let (w, h) = self.canvas;
        if w > self.gpu.max_texture || h * 3 / 2 > self.gpu.max_texture {
            anyhow::bail!(
                "canvas {w}x{h} is larger than this GPU allows ({})",
                self.gpu.max_texture
            );
        }
        let canvas = self.pool.take(&self.gpu, w, h, RGBA);
        let bg = parse_color(&p.settings.background).unwrap_or([0.0, 0.0, 0.0, 1.0]);
        clear(enc, &canvas, premul(bg));
        for track in &p.tracks {
            if track.kind != TrackKind::Video || track.hidden {
                continue;
            }
            self.draw_track(enc, track, t, &canvas)?;
            if self.opts.lookahead > 0.0 {
                self.prefetch(track, t);
            }
        }
        Ok(canvas)
    }

    fn prefetch(&mut self, track: &Track, t: f64) {
        let ahead = self.opts.lookahead;
        for c in &track.clips {
            if c.start > t && c.start <= t + ahead && c.kind() == ClipKind::Media {
                let Some((path, info, size)) = self.media_plan(c) else {
                    continue;
                };
                if !info.still {
                    let src = c.source_time(c.start);
                    self.media.prefetch(
                        &self.gpu,
                        &c.id,
                        &path,
                        size.0,
                        size.1,
                        info.fps,
                        info.duration,
                        src,
                    );
                }
            }
        }
    }

    fn draw_track(
        &mut self,
        enc: &mut wgpu::CommandEncoder,
        track: &Track,
        t: f64,
        canvas: &wgpu::Texture,
    ) -> Result<()> {
        for b in &track.clips {
            let Some(tr) = &b.transition else { continue };
            let d = tr.duration;
            let w0 = b.start - d / 2.0;
            if d <= 0.0 || t < w0 || t >= w0 + d {
                continue;
            }
            let Some(plugin) = self
                .registry
                .get(&tr.plugin)
                .filter(|p| p.manifest.kind == PluginKind::Transition)
                .cloned()
            else {
                self.warnings
                    .insert(format!("clip {}: unknown transition '{}'", b.id, tr.plugin));
                continue;
            };
            let a = track
                .clips
                .iter()
                .filter(|c| {
                    !std::ptr::eq(*c, b) && c.end() <= b.start + 0.05 && c.end() >= b.start - 0.05
                })
                .max_by(|x, y| x.end().total_cmp(&y.end()));
            let (w, h) = self.canvas;
            let ta = self.pool.take(&self.gpu, w, h, RGBA);
            let tb = self.pool.take(&self.gpu, w, h, RGBA);
            clear(enc, &ta, [0.0; 4]);
            clear(enc, &tb, [0.0; 4]);
            if let Some(a) = a {
                self.draw_clip(enc, a, t, &ta)?;
            }
            self.draw_clip(enc, b, t, &tb)?;
            let out = self.pool.take(&self.gpu, w, h, RGBA);
            let prog = ((t - w0) / d) as f32;
            let fw = [
                w as f32,
                h as f32,
                (t - w0) as f32,
                prog,
                d as f32,
                seed(&b.id),
                self.beats.beat(t),
                self.beats.bar(t),
            ];
            let params = plugin.param_values(&|id| tr.params.get(id).copied());
            self.run_plugin(enc, &plugin, &ta, &tb, &out, fw, params)?;
            self.composite(
                enc,
                &out,
                canvas,
                [w as f64, h as f64],
                [w as f64 / 2.0, h as f64 / 2.0],
                0.0,
                1.0,
                [0.0; 4],
                Some(Blend::Normal),
            );
            return Ok(());
        }
        for c in &track.clips {
            if c.contains(t) {
                self.draw_clip(enc, c, t, canvas)?;
            }
        }
        Ok(())
    }

    fn draw_clip(
        &mut self,
        enc: &mut wgpu::CommandEncoder,
        c: &Clip,
        t: f64,
        target: &wgpu::Texture,
    ) -> Result<()> {
        let local = t - c.start;
        let pose = c.animate.pose(local, c.duration);
        let opacity = c.transform.opacity.at(local) * fade(c, local) * pose.opacity;
        if opacity <= 0.0 {
            return Ok(());
        }
        let (w, h) = self.canvas;
        // An adjustment layer works on a copy of everything below it, so
        // its transform and shake move that picture like a camera.
        let (layer, blend) = if c.kind() == ClipKind::Adjust {
            let snap = self.pool.take(&self.gpu, w, h, RGBA);
            enc.copy_texture_to_texture(
                target.as_image_copy(),
                snap.as_image_copy(),
                target.size(),
            );
            let size = (w as f64, h as f64);
            (Layer { tex: snap, size }, Blend::Normal)
        } else {
            let Some(layer) = self.clip_layer(enc, c, t)? else {
                return Ok(());
            };
            (layer, c.blend)
        };
        let mut layer = self.effects(enc, c, t, layer)?;
        let s = self.opts.scale;
        if pose.blur > 0.5 {
            layer = self.motion_blur(enc, c, t, layer, pose.blur * s)?;
        }
        let (size, canvas) = (layer.size, self.canvas);
        let at = move |x: f64| shutter::place(c, x, size, canvas, s);
        let times = self.shutter_times(c, local, at);
        if times.len() < 2 {
            let p = at(local);
            self.composite(
                enc,
                &layer.tex,
                target,
                p.size,
                p.center,
                p.rot,
                p.opacity,
                p.crop,
                Some(blend),
            );
            return Ok(());
        }
        // Motion blur: add the layer at every sample time into a float
        // canvas, then lay the average down with the clip's blend mode.
        let acc = self.pool.take(&self.gpu, w, h, ACC);
        clear(enc, &acc, [0.0; 4]);
        let weight = 1.0 / times.len() as f64;
        for x in times {
            let p = at(x);
            self.accumulate(enc, &layer.tex, &acc, &p, p.opacity * weight);
        }
        let full = [w as f64, h as f64];
        self.composite(
            enc,
            &acc,
            target,
            full,
            [full[0] / 2.0, full[1] / 2.0],
            0.0,
            1.0,
            [0.0; 4],
            Some(blend),
        );
        Ok(())
    }

    /// Local times to draw `c` at for motion blur: just `local` when blur
    /// is off or the clip barely moves during the shutter.
    fn shutter_times(&self, c: &Clip, local: f64, at: impl Fn(f64) -> Place) -> Vec<f64> {
        let (on, shutter, max) = self.blur;
        if !c.motion_blur.unwrap_or(on) || shutter <= 0.0 {
            return vec![local];
        }
        let edge = |d: f64| at((local + d).clamp(0.0, c.duration.max(0.0)));
        let (a, m, b) = (edge(-shutter / 2.0), at(local), edge(shutter / 2.0));
        let travel = a.travel(&b).max(2.0 * a.travel(&m).max(m.travel(&b)));
        match shutter::samples(travel, max) {
            n if n < 2 => vec![local],
            n => shutter::times(local, shutter, n, c.duration),
        }
    }

    /// Adds `src` placed at `p` into the float canvas `acc`.
    fn accumulate(
        &mut self,
        enc: &mut wgpu::CommandEncoder,
        src: &wgpu::Texture,
        acc: &wgpu::Texture,
        p: &Place,
        opacity: f64,
    ) {
        let u = comp_uniform(acc.size(), p.size, p.center, p.rot, opacity, p.crop);
        let (ub, uo) = self.arena.push(&self.gpu, bytemuck::cast_slice(&u));
        let bg = bind_group(
            &self.gpu,
            &self.pipes.comp_layout,
            &[
                Res::Uni(&ub, uo, 48),
                Res::Tex(src),
                Res::Samp(&self.pipes.sampler),
            ],
        );
        pass(enc, acc, &self.pipes.accum, &bg, None);
    }

    /// Media file to decode, its info and the decode size.
    /// Size of a source before fitting; HTML pages have the project size.
    fn native(&self, path: &Path, info: &fw_media::MediaInfo) -> (f64, f64) {
        if fw_media::is_html_path(path) {
            (self.layout.0 as f64, self.layout.1 as f64)
        } else {
            (info.width.max(2) as f64, info.height.max(2) as f64)
        }
    }

    fn media_plan(&mut self, c: &Clip) -> Option<(PathBuf, fw_media::MediaInfo, (u32, u32))> {
        let src = c.src.as_deref()?;
        let path = fw_media::resolve(&self.base, src);
        let info = match fw_media::probe(&path) {
            Ok(i) if i.has_video => i,
            Ok(_) => return None,
            Err(e) => {
                self.warnings.insert(format!("clip {}: {e:#}", c.id));
                return None;
            }
        };
        let (w, h) = self.canvas;
        let native = self.native(&path, &info);
        let base = fit_size(
            c.transform.fit,
            native,
            (w as f64, h as f64),
            self.opts.scale,
        );
        let size = if fw_media::svg::is_svg_path(&path) {
            // Vectors are drawn at the size they show, even when small.
            fw_media::svg::draw_size(base, &c.transform.scale)
        } else {
            let grow = c.transform.scale.max_value().clamp(1.0, 4.0);
            let k = ((base.0 * grow) / native.0).min(1.0);
            (even(native.0 * k), even(native.1 * k))
        };
        let mut decode = path.clone();
        if self.opts.proxies && !info.still {
            let proxy = fw_media::proxy::proxy_path(&self.base, &path);
            if proxy.exists() {
                decode = proxy;
            }
        }
        Some((decode, info, size))
    }

    fn clip_layer(
        &mut self,
        enc: &mut wgpu::CommandEncoder,
        c: &Clip,
        t: f64,
    ) -> Result<Option<Layer>> {
        let (w, h) = self.canvas;
        let s = self.opts.scale;
        match c.kind() {
            ClipKind::Color => {
                let col = c
                    .color
                    .as_deref()
                    .and_then(parse_color)
                    .unwrap_or([0.0, 0.0, 0.0, 1.0]);
                let tex = self.pool.take(&self.gpu, w, h, RGBA);
                clear(enc, &tex, premul(col));
                Ok(Some(Layer {
                    tex,
                    size: (w as f64, h as f64),
                }))
            }
            ClipKind::Text => {
                let Some(style) = &c.text else {
                    return Ok(None);
                };
                let grow = c.transform.scale.max_value().clamp(1.0, 4.0);
                let extra = if c.effects.is_empty() && !c.animate.blurs() {
                    0.0
                } else {
                    style.size * s * grow * 0.6
                };
                let max_w = if style.max_width > 0.0 {
                    style.max_width * s
                } else {
                    w as f64 * 0.88
                } * grow;
                let mut hsh = DefaultHasher::new();
                serde_json::to_string(style)
                    .unwrap_or_default()
                    .hash(&mut hsh);
                (
                    s.to_bits(),
                    grow.to_bits(),
                    max_w.to_bits(),
                    extra.to_bits(),
                )
                    .hash(&mut hsh);
                let looks = glyph_looks(style, t - c.start, c.duration);
                hash_looks(&looks, (style.size * s * grow) as f32, &mut hsh);
                let key = hsh.finish();
                let (tex, grow) = match self.texts.get(key) {
                    Some(hit) => hit,
                    None => {
                        let (font, found) = self.fonts.get(&style.font, &self.base);
                        if !found {
                            self.warnings.insert(format!(
                                "clip {}: font '{}' not found, using Anton",
                                c.id, style.font
                            ));
                        }
                        let img = rasterize(
                            style,
                            &font,
                            (s * grow) as f32,
                            max_w as f32,
                            extra as f32,
                            &looks,
                        );
                        let tex = self.gpu.texture(img.width, img.height, RGBA);
                        self.gpu.upload(&tex, &img.rgba, img.width * 4);
                        let bytes = img.rgba.len() as u64;
                        self.texts.insert(key, (tex.clone(), grow), bytes);
                        (tex, grow)
                    }
                };
                let sz = tex.size();
                Ok(Some(Layer {
                    tex,
                    size: (sz.width as f64 / grow, sz.height as f64 / grow),
                }))
            }
            ClipKind::Media => {
                let Some((path, info, size)) = self.media_plan(c) else {
                    return Ok(None);
                };
                let native = self.native(&path, &info);
                let base = fit_size(c.transform.fit, native, (w as f64, h as f64), s);
                let tex = if fw_media::is_html_path(&path) {
                    // Drawn at the size it shows, sharper when it zooms in.
                    let (lw, lh, fps) = self.layout;
                    let grow = c.transform.scale.max_value().clamp(1.0, 4.0);
                    let zoom = (base.0 / lw as f64 * grow).min(4096.0 / lw.max(lh) as f64);
                    self.media.html(
                        &self.gpu,
                        &self.base,
                        &path,
                        (lw, lh),
                        zoom,
                        fps,
                        c.source_time(t),
                    )
                } else if info.still {
                    self.media.image(&self.gpu, &path, size.0, size.1)
                } else {
                    let src_t = c.source_time(t);
                    self.media.video(
                        &self.gpu,
                        &self.pipes,
                        &mut self.pool,
                        enc,
                        &c.id,
                        &path,
                        size,
                        info.fps,
                        info.duration,
                        src_t,
                    )
                };
                match tex {
                    Ok(tex) => Ok(Some(Layer { tex, size: base })),
                    // Fail the render rather than leave the layer out.
                    Err(e) if e.is::<fw_media::html::BrowserLost>() => {
                        Err(e.context(format!("clip {}", c.id)))
                    }
                    Err(e) => {
                        self.warnings.insert(format!("clip {}: {e:#}", c.id));
                        Ok(None)
                    }
                }
            }
            ClipKind::Shape => Ok(self.shape_layer(enc, c, t)),
            ClipKind::Adjust => Ok(None),
        }
    }

    /// Draws a shape clip with the SDF shader into a fresh texture, sharp
    /// at the size it shows (up to 4x for clips that scale up), with the
    /// shape centred so it sits at the clip's position.
    fn shape_layer(&mut self, enc: &mut wgpu::CommandEncoder, c: &Clip, t: f64) -> Option<Layer> {
        let style = c.shape.as_ref()?;
        for p in style.problems() {
            self.warnings.insert(format!("clip {}: {p}", c.id));
        }
        let s = self.opts.scale;
        let k = s * c.transform.scale.max_value().clamp(1.0, 4.0);
        // Room for effects and blurs to spread past the shape.
        let extra = if c.effects.is_empty() && !c.animate.blurs() {
            0.0
        } else {
            let (w, h) = style.max_size();
            (w.max(h).max(0.0) * k * 0.25).clamp(24.0, 128.0) / k
        };
        let max_tex = self.gpu.max_texture.min(8192);
        let local = t - c.start;
        let plan = shape::plan(style, local, k, extra, max_tex)?;
        let (tw, th) = plan.tex;
        let tex = self.pool.take(&self.gpu, tw, th, RGBA);
        // Edges one canvas pixel wide at the scale the layer shows now (as
        // `shutter::place` sizes it), often below the scale it was made for.
        let shown = c.transform.scale.at(local) * c.animate.pose(local, c.duration).scale;
        let aa = shape::edge_width(plan.k / (s * shown.abs()));
        let u = shape::uniform(&plan.frame, plan.tex, aa);
        let (ub, uo) = self.arena.push(&self.gpu, bytemuck::cast_slice(&u));
        let bg = bind_group(
            &self.gpu,
            &self.pipes.shape_layout,
            &[Res::Uni(&ub, uo, shape::UNIFORM_BYTES)],
        );
        pass(enc, &tex, &self.pipes.shape, &bg, Some([0.0; 4]));
        let px = s / plan.k;
        Some(Layer {
            tex,
            size: (tw as f64 * px, th as f64 * px),
        })
    }

    /// Runs the clip's effects on `layer` at timeline time `t`.
    fn effects(
        &mut self,
        enc: &mut wgpu::CommandEncoder,
        c: &Clip,
        t: f64,
        mut layer: Layer,
    ) -> Result<Layer> {
        let local = t - c.start;
        for e in c.effects.iter().filter(|e| !e.disabled) {
            let Some(plugin) = self
                .registry
                .get(&e.plugin)
                .filter(|p| p.manifest.kind == PluginKind::Effect)
                .cloned()
            else {
                self.warnings
                    .insert(format!("clip {}: unknown effect '{}'", c.id, e.plugin));
                continue;
            };
            let sz = layer.tex.size();
            let out = self.pool.take(&self.gpu, sz.width, sz.height, RGBA);
            let fw = fw_uniform(sz, c, t, &self.beats);
            let params = plugin.param_values(&|id| e.params.get(id).map(|a| a.at(local)));
            if self.run_plugin(enc, &plugin, &layer.tex, &layer.tex, &out, fw, params)? {
                layer.tex = out;
            }
        }
        Ok(layer)
    }

    /// Blur from an in/out animation (blur, whip) at timeline time `t`,
    /// `radius` in canvas pixels.
    fn motion_blur(
        &mut self,
        enc: &mut wgpu::CommandEncoder,
        c: &Clip,
        t: f64,
        mut layer: Layer,
        radius: f64,
    ) -> Result<Layer> {
        let Some(plugin) = self.registry.get("blur").cloned() else {
            return Ok(layer);
        };
        let sz = layer.tex.size();
        let out = self.pool.take(&self.gpu, sz.width, sz.height, RGBA);
        let fw = fw_uniform(sz, c, t, &self.beats);
        let r = radius * sz.width as f64 / layer.size.0.max(1.0);
        let params = plugin.param_values(&|id| (id == "radius").then_some(r.min(80.0)));
        if self.run_plugin(enc, &plugin, &layer.tex, &layer.tex, &out, fw, params)? {
            layer.tex = out;
        }
        Ok(layer)
    }

    #[allow(clippy::too_many_arguments)]
    fn run_plugin(
        &mut self,
        enc: &mut wgpu::CommandEncoder,
        plugin: &fw_plugins::Plugin,
        a: &wgpu::Texture,
        b: &wgpu::Texture,
        out: &wgpu::Texture,
        fw: [f32; 8],
        params: [f32; 16],
    ) -> Result<bool> {
        let pipeline = match self.pipes.plugin(&self.gpu, plugin) {
            Ok(Some(p)) => p.clone(),
            Ok(None) => return Ok(false),
            Err(e) => {
                self.warnings
                    .insert(format!("plugin {}: {e:#}", plugin.id()));
                return Ok(false);
            }
        };
        let (ub, uo) = self.arena.push(&self.gpu, bytemuck::cast_slice(&fw));
        let (pb, po) = self.arena.push(&self.gpu, bytemuck::cast_slice(&params));
        let bg = bind_group(
            &self.gpu,
            &self.pipes.plugin_layout,
            &[
                Res::Uni(&ub, uo, 32),
                Res::Uni(&pb, po, 64),
                Res::Tex(a),
                Res::Tex(b),
                Res::Samp(&self.pipes.sampler),
            ],
        );
        pass(enc, out, &pipeline, &bg, Some([0.0; 4]));
        Ok(true)
    }

    #[allow(clippy::too_many_arguments)]
    fn composite(
        &mut self,
        enc: &mut wgpu::CommandEncoder,
        src: &wgpu::Texture,
        target: &wgpu::Texture,
        size: [f64; 2],
        center: [f64; 2],
        rot: f64,
        opacity: f64,
        crop: [f64; 4],
        blend: Option<Blend>,
    ) {
        if let Some(mode) = blend.and_then(|b| b.shader_mode()) {
            self.composite_mixed(enc, src, target, [size, center], rot, opacity, crop, mode);
            return;
        }
        let u = comp_uniform(target.size(), size, center, rot, opacity, crop);
        let (ub, uo) = self.arena.push(&self.gpu, bytemuck::cast_slice(&u));
        let bg = bind_group(
            &self.gpu,
            &self.pipes.comp_layout,
            &[
                Res::Uni(&ub, uo, 48),
                Res::Tex(src),
                Res::Samp(&self.pipes.sampler),
            ],
        );
        pass(enc, target, self.pipes.composite(blend), &bg, None);
    }

    /// Composite with a blend mode the GPU blend state can't do: copy the
    /// canvas, then mix layer and copy in the blend shader.
    #[allow(clippy::too_many_arguments)]
    fn composite_mixed(
        &mut self,
        enc: &mut wgpu::CommandEncoder,
        src: &wgpu::Texture,
        target: &wgpu::Texture,
        [size, center]: [[f64; 2]; 2],
        rot: f64,
        opacity: f64,
        crop: [f64; 4],
        mode: u32,
    ) {
        let ts = target.size();
        let back = self.pool.take(&self.gpu, ts.width, ts.height, RGBA);
        enc.copy_texture_to_texture(target.as_image_copy(), back.as_image_copy(), ts);
        let f = comp_uniform(ts, size, center, rot, opacity, crop);
        let mut u = [0u32; 16];
        for (d, v) in u.iter_mut().zip(f) {
            *d = v.to_bits();
        }
        u[12] = mode;
        let (ub, uo) = self.arena.push(&self.gpu, bytemuck::cast_slice(&u));
        let bg = bind_group(
            &self.gpu,
            &self.pipes.blend_layout,
            &[
                Res::Uni(&ub, uo, 64),
                Res::Tex(src),
                Res::Samp(&self.pipes.sampler),
                Res::Tex(&back),
            ],
        );
        pass(enc, target, &self.pipes.blend, &bg, None);
    }

    /// The frame at `t` as RGBA bytes (width, height, pixels).
    pub fn frame_rgba(&mut self, p: &Project, t: f64) -> Result<(u32, u32, Vec<u8>)> {
        let canvas = self.render(p, t)?;
        let sz = canvas.size();
        Ok((sz.width, sz.height, self.gpu.read(&canvas, 4)?))
    }

    /// The frame at `t` as one I420 buffer, ready for the encoder.
    pub fn frame_i420(&mut self, p: &Project, t: f64) -> Result<Vec<u8>> {
        let mut enc = self.gpu.device.create_command_encoder(&Default::default());
        let canvas = self.render_into(&mut enc, p, t)?;
        let (w, h) = self.canvas;
        let packed = self.pool.take(&self.gpu, w, h * 3 / 2, R8);
        let u: [u32; 4] = [w, h, 0, 0];
        let (ub, uo) = self.arena.push(&self.gpu, bytemuck::cast_slice(&u));
        let bg = bind_group(
            &self.gpu,
            &self.pipes.pack_layout,
            &[
                Res::Uni(&ub, uo, 16),
                Res::Tex(&canvas),
                Res::Samp(&self.pipes.sampler),
            ],
        );
        pass(&mut enc, &packed, &self.pipes.pack, &bg, None);
        self.submit(enc);
        self.gpu.read(&packed, 1)
    }

    /// Saves the frame at `t` as PNG.
    pub fn frame_png(&mut self, p: &Project, t: f64, out: &Path) -> Result<()> {
        let (w, h, data) = self.frame_rgba(p, t)?;
        crate::write_png(out, w, h, &data)
    }
}
