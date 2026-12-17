//! Render pipelines: built-in passes and a cache of plugin shaders.

use std::collections::HashMap;
use std::hash::{DefaultHasher, Hash, Hasher};

use anyhow::Result;
use fw_core::Blend;
use fw_plugins::Plugin;

use crate::gpu::{Gpu, R8, RGBA};
use crate::shaders;

/// Float canvas that motion blur samples are added into.
pub const ACC: wgpu::TextureFormat = wgpu::TextureFormat::Rgba16Float;

fn tex_entry(binding: u32) -> wgpu::BindGroupLayoutEntry {
    wgpu::BindGroupLayoutEntry {
        binding,
        visibility: wgpu::ShaderStages::FRAGMENT,
        ty: wgpu::BindingType::Texture {
            sample_type: wgpu::TextureSampleType::Float { filterable: true },
            view_dimension: wgpu::TextureViewDimension::D2,
            multisampled: false,
        },
        count: None,
    }
}

fn samp_entry(binding: u32) -> wgpu::BindGroupLayoutEntry {
    wgpu::BindGroupLayoutEntry {
        binding,
        visibility: wgpu::ShaderStages::FRAGMENT,
        ty: wgpu::BindingType::Sampler(wgpu::SamplerBindingType::Filtering),
        count: None,
    }
}

fn uni_entry(binding: u32) -> wgpu::BindGroupLayoutEntry {
    wgpu::BindGroupLayoutEntry {
        binding,
        visibility: wgpu::ShaderStages::FRAGMENT,
        ty: wgpu::BindingType::Buffer {
            ty: wgpu::BufferBindingType::Uniform,
            has_dynamic_offset: false,
            min_binding_size: None,
        },
        count: None,
    }
}

pub enum Res<'a> {
    Tex(&'a wgpu::Texture),
    Samp(&'a wgpu::Sampler),
    Uni(&'a wgpu::Buffer, u64, u64),
}

pub fn bind_group(gpu: &Gpu, layout: &wgpu::BindGroupLayout, res: &[Res]) -> wgpu::BindGroup {
    let views: Vec<Option<wgpu::TextureView>> = res
        .iter()
        .map(|r| match r {
            Res::Tex(t) => Some(t.create_view(&Default::default())),
            _ => None,
        })
        .collect();
    let entries: Vec<wgpu::BindGroupEntry> = res
        .iter()
        .enumerate()
        .map(|(i, r)| wgpu::BindGroupEntry {
            binding: i as u32,
            resource: match r {
                Res::Tex(_) => wgpu::BindingResource::TextureView(
                    views[i].as_ref().unwrap_or_else(|| unreachable!()),
                ),
                Res::Samp(s) => wgpu::BindingResource::Sampler(s),
                Res::Uni(b, off, size) => wgpu::BindingResource::Buffer(wgpu::BufferBinding {
                    buffer: b,
                    offset: *off,
                    size: wgpu::BufferSize::new(*size),
                }),
            },
        })
        .collect();
    gpu.device.create_bind_group(&wgpu::BindGroupDescriptor {
        label: None,
        layout,
        entries: &entries,
    })
}

fn blend_state(b: Option<Blend>) -> Option<wgpu::BlendState> {
    use wgpu::{BlendComponent as C, BlendFactor as F, BlendOperation as O};
    let comp = |src, dst| C {
        src_factor: src,
        dst_factor: dst,
        operation: O::Add,
    };
    let alpha = comp(F::One, F::OneMinusSrcAlpha);
    Some(match b? {
        Blend::Normal => wgpu::BlendState::PREMULTIPLIED_ALPHA_BLENDING,
        Blend::Add => wgpu::BlendState {
            color: comp(F::One, F::One),
            alpha,
        },
        Blend::Screen => wgpu::BlendState {
            color: comp(F::One, F::OneMinusSrc),
            alpha,
        },
        Blend::Multiply => wgpu::BlendState {
            color: comp(F::Dst, F::OneMinusSrcAlpha),
            alpha,
        },
        // The rest is mixed in the blend shader, which writes the result.
        _ => return None,
    })
}

fn pipeline(
    gpu: &Gpu,
    src: &str,
    layout: &wgpu::BindGroupLayout,
    vs: &str,
    fs: &str,
    format: wgpu::TextureFormat,
    blend: Option<Blend>,
) -> wgpu::RenderPipeline {
    pipeline_with(gpu, src, layout, [vs, fs], format, blend_state(blend))
}

/// Pure addition of colour and alpha, for summing motion blur samples.
const SUM: wgpu::BlendState = wgpu::BlendState {
    color: wgpu::BlendComponent {
        src_factor: wgpu::BlendFactor::One,
        dst_factor: wgpu::BlendFactor::One,
        operation: wgpu::BlendOperation::Add,
    },
    alpha: wgpu::BlendComponent {
        src_factor: wgpu::BlendFactor::One,
        dst_factor: wgpu::BlendFactor::One,
        operation: wgpu::BlendOperation::Add,
    },
};

fn pipeline_with(
    gpu: &Gpu,
    src: &str,
    layout: &wgpu::BindGroupLayout,
    [vs, fs]: [&str; 2],
    format: wgpu::TextureFormat,
    blend: Option<wgpu::BlendState>,
) -> wgpu::RenderPipeline {
    let module = gpu
        .device
        .create_shader_module(wgpu::ShaderModuleDescriptor {
            label: None,
            source: wgpu::ShaderSource::Wgsl(src.into()),
        });
    let pl = gpu
        .device
        .create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: None,
            bind_group_layouts: &[Some(layout)],
            immediate_size: 0,
        });
    gpu.device
        .create_render_pipeline(&wgpu::RenderPipelineDescriptor {
            label: None,
            layout: Some(&pl),
            vertex: wgpu::VertexState {
                module: &module,
                entry_point: Some(vs),
                compilation_options: Default::default(),
                buffers: &[],
            },
            primitive: wgpu::PrimitiveState::default(),
            depth_stencil: None,
            multisample: wgpu::MultisampleState::default(),
            fragment: Some(wgpu::FragmentState {
                module: &module,
                entry_point: Some(fs),
                compilation_options: Default::default(),
                targets: &[Some(wgpu::ColorTargetState {
                    format,
                    blend,
                    write_mask: wgpu::ColorWrites::ALL,
                })],
            }),
            multiview_mask: None,
            cache: None,
        })
}

pub struct Pipes {
    pub sampler: wgpu::Sampler,
    pub yuv_layout: wgpu::BindGroupLayout,
    pub yuv: wgpu::RenderPipeline,
    pub comp_layout: wgpu::BindGroupLayout,
    comp: [wgpu::RenderPipeline; 5],
    /// Adds a placed layer into an `ACC` canvas (motion blur).
    pub accum: wgpu::RenderPipeline,
    pub blend_layout: wgpu::BindGroupLayout,
    pub blend: wgpu::RenderPipeline,
    pub pack_layout: wgpu::BindGroupLayout,
    pub pack: wgpu::RenderPipeline,
    /// Draws a vector shape into an empty layer texture.
    pub shape_layout: wgpu::BindGroupLayout,
    pub shape: wgpu::RenderPipeline,
    pub plugin_layout: wgpu::BindGroupLayout,
    plugins: HashMap<String, (u64, Option<wgpu::RenderPipeline>)>,
}

impl Pipes {
    pub fn new(gpu: &Gpu) -> Pipes {
        let d = &gpu.device;
        let layout = |e: &[wgpu::BindGroupLayoutEntry]| {
            d.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
                label: None,
                entries: e,
            })
        };
        let sampler = d.create_sampler(&wgpu::SamplerDescriptor {
            address_mode_u: wgpu::AddressMode::ClampToEdge,
            address_mode_v: wgpu::AddressMode::ClampToEdge,
            mag_filter: wgpu::FilterMode::Linear,
            min_filter: wgpu::FilterMode::Linear,
            ..Default::default()
        });
        let yuv_layout = layout(&[tex_entry(0), tex_entry(1), tex_entry(2), samp_entry(3)]);
        let comp_layout = layout(&[uni_entry(0), tex_entry(1), samp_entry(2)]);
        let pack_layout = layout(&[uni_entry(0), tex_entry(1), samp_entry(2)]);
        let blend_layout = layout(&[uni_entry(0), tex_entry(1), samp_entry(2), tex_entry(3)]);
        let blend_src = format!("{}{}", shaders::VS, shaders::BLEND);
        let plugin_layout = layout(&[
            uni_entry(0),
            uni_entry(1),
            tex_entry(2),
            tex_entry(3),
            samp_entry(4),
        ]);
        let yuv_src = format!("{}{}", shaders::VS, shaders::YUV);
        let comp_src = format!("{}{}", shaders::VS, shaders::COMPOSITE);
        let pack_src = format!("{}{}", shaders::VS, shaders::PACK);
        let shape_layout = layout(&[uni_entry(0)]);
        let shape_src = format!("{}{}", shaders::VS, shaders::SHAPE);
        let cp = |b| pipeline(gpu, &comp_src, &comp_layout, "vs", "fs", RGBA, b);
        Pipes {
            yuv: pipeline(gpu, &yuv_src, &yuv_layout, "vs", "fs", RGBA, None),
            comp: [
                cp(Some(Blend::Normal)),
                cp(Some(Blend::Add)),
                cp(Some(Blend::Screen)),
                cp(Some(Blend::Multiply)),
                cp(None),
            ],
            accum: pipeline_with(gpu, &comp_src, &comp_layout, ["vs", "fs"], ACC, Some(SUM)),
            blend: pipeline(gpu, &blend_src, &blend_layout, "vs", "fs", RGBA, None),
            blend_layout,
            pack: pipeline(gpu, &pack_src, &pack_layout, "vs", "fs", R8, None),
            shape: pipeline(gpu, &shape_src, &shape_layout, "vs", "fs", RGBA, None),
            shape_layout,
            sampler,
            yuv_layout,
            comp_layout,
            pack_layout,
            plugin_layout,
            plugins: HashMap::new(),
        }
    }

    /// `None` = replace the target instead of blending.
    pub fn composite(&self, blend: Option<Blend>) -> &wgpu::RenderPipeline {
        match blend {
            Some(Blend::Normal) => &self.comp[0],
            Some(Blend::Add) => &self.comp[1],
            Some(Blend::Screen) => &self.comp[2],
            Some(Blend::Multiply) => &self.comp[3],
            Some(_) | None => &self.comp[4],
        }
    }

    /// Compiled pipeline of a plugin. Re-compiles when its code changed, so
    /// editing a shader file shows up on the next frame. Broken shaders give
    /// an error once and are skipped.
    pub fn plugin(&mut self, gpu: &Gpu, p: &Plugin) -> Result<Option<&wgpu::RenderPipeline>> {
        let mut h = DefaultHasher::new();
        p.source.hash(&mut h);
        p.manifest.params.len().hash(&mut h);
        for prm in &p.manifest.params {
            prm.id.hash(&mut h);
        }
        let hash = h.finish();
        let fresh = self.plugins.get(p.id()).is_none_or(|(old, _)| *old != hash);
        if fresh {
            let built = match fw_plugins::check(p) {
                Ok(()) => Ok(pipeline(
                    gpu,
                    &p.wgsl(),
                    &self.plugin_layout,
                    "fw_vs",
                    "fw_fs",
                    RGBA,
                    None,
                )),
                Err(e) => Err(e),
            };
            match built {
                Ok(pl) => {
                    self.plugins.insert(p.id().to_string(), (hash, Some(pl)));
                }
                Err(e) => {
                    self.plugins.insert(p.id().to_string(), (hash, None));
                    return Err(e);
                }
            }
        }
        Ok(self.plugins.get(p.id()).and_then(|(_, pl)| pl.as_ref()))
    }
}

/// Runs one fullscreen pass into `target`.
pub fn pass(
    enc: &mut wgpu::CommandEncoder,
    target: &wgpu::Texture,
    pipeline: &wgpu::RenderPipeline,
    bind: &wgpu::BindGroup,
    clear: Option<[f64; 4]>,
) {
    let view = target.create_view(&Default::default());
    let load = match clear {
        Some([r, g, b, a]) => wgpu::LoadOp::Clear(wgpu::Color { r, g, b, a }),
        None => wgpu::LoadOp::Load,
    };
    let mut rp = enc.begin_render_pass(&wgpu::RenderPassDescriptor {
        label: None,
        color_attachments: &[Some(wgpu::RenderPassColorAttachment {
            view: &view,
            depth_slice: None,
            resolve_target: None,
            ops: wgpu::Operations {
                load,
                store: wgpu::StoreOp::Store,
            },
        })],
        depth_stencil_attachment: None,
        timestamp_writes: None,
        occlusion_query_set: None,
        multiview_mask: None,
    });
    rp.set_pipeline(pipeline);
    rp.set_bind_group(0, bind, &[]);
    rp.draw(0..3, 0..1);
}

/// Clears a texture to a colour.
pub fn clear(enc: &mut wgpu::CommandEncoder, target: &wgpu::Texture, [r, g, b, a]: [f64; 4]) {
    let view = target.create_view(&Default::default());
    let _ = enc.begin_render_pass(&wgpu::RenderPassDescriptor {
        label: None,
        color_attachments: &[Some(wgpu::RenderPassColorAttachment {
            view: &view,
            depth_slice: None,
            resolve_target: None,
            ops: wgpu::Operations {
                load: wgpu::LoadOp::Clear(wgpu::Color { r, g, b, a }),
                store: wgpu::StoreOp::Store,
            },
        })],
        depth_stencil_attachment: None,
        timestamp_writes: None,
        occlusion_query_set: None,
        multiview_mask: None,
    });
}
