//! GPU context, texture pool and a per-frame uniform arena.

use std::collections::HashMap;

use anyhow::{Context, Result};

pub const RGBA: wgpu::TextureFormat = wgpu::TextureFormat::Rgba8Unorm;
pub const R8: wgpu::TextureFormat = wgpu::TextureFormat::R8Unorm;

pub struct Gpu {
    pub device: wgpu::Device,
    pub queue: wgpu::Queue,
    pub adapter: String,
    pub backend: String,
    pub max_texture: u32,
}

impl Gpu {
    /// Headless GPU (no window). Prefers the fast discrete GPU.
    pub fn new() -> Result<Gpu> {
        let instance =
            wgpu::Instance::new(wgpu::InstanceDescriptor::new_without_display_handle_from_env());
        let adapter = pollster::block_on(instance.request_adapter(&wgpu::RequestAdapterOptions {
            power_preference: wgpu::PowerPreference::HighPerformance,
            ..Default::default()
        }))
        .context("no usable GPU found (Vulkan, DX12 or Metal needed)")?;
        let info = adapter.get_info();
        let limits = adapter.limits();
        let (device, queue) = pollster::block_on(adapter.request_device(&wgpu::DeviceDescriptor {
            label: Some("framewave"),
            required_limits: limits.clone(),
            memory_hints: wgpu::MemoryHints::Performance,
            ..Default::default()
        }))
        .context("cannot open the GPU")?;
        Ok(Gpu {
            device,
            queue,
            adapter: info.name,
            backend: format!("{:?}", info.backend),
            max_texture: limits.max_texture_dimension_2d,
        })
    }

    pub fn texture(&self, w: u32, h: u32, format: wgpu::TextureFormat) -> wgpu::Texture {
        self.device.create_texture(&wgpu::TextureDescriptor {
            label: None,
            size: wgpu::Extent3d {
                width: w.max(1),
                height: h.max(1),
                depth_or_array_layers: 1,
            },
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format,
            usage: wgpu::TextureUsages::TEXTURE_BINDING
                | wgpu::TextureUsages::RENDER_ATTACHMENT
                | wgpu::TextureUsages::COPY_SRC
                | wgpu::TextureUsages::COPY_DST,
            view_formats: &[],
            texture_binding_view_dimension: None,
        })
    }

    pub fn upload(&self, tex: &wgpu::Texture, data: &[u8], bytes_per_row: u32) {
        let size = tex.size();
        self.queue.write_texture(
            wgpu::TexelCopyTextureInfo {
                texture: tex,
                mip_level: 0,
                origin: wgpu::Origin3d::ZERO,
                aspect: wgpu::TextureAspect::All,
            },
            data,
            wgpu::TexelCopyBufferLayout {
                offset: 0,
                bytes_per_row: Some(bytes_per_row),
                rows_per_image: None,
            },
            size,
        );
    }

    /// Reads a texture back to the CPU (rows without padding).
    pub fn read(&self, tex: &wgpu::Texture, bytes_per_pixel: u32) -> Result<Vec<u8>> {
        let size = tex.size();
        let row = size.width * bytes_per_pixel;
        let padded = row.div_ceil(256) * 256;
        let buf = self.device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("readback"),
            size: padded as u64 * size.height as u64,
            usage: wgpu::BufferUsages::MAP_READ | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        let mut enc = self.device.create_command_encoder(&Default::default());
        enc.copy_texture_to_buffer(
            wgpu::TexelCopyTextureInfo {
                texture: tex,
                mip_level: 0,
                origin: wgpu::Origin3d::ZERO,
                aspect: wgpu::TextureAspect::All,
            },
            wgpu::TexelCopyBufferInfo {
                buffer: &buf,
                layout: wgpu::TexelCopyBufferLayout {
                    offset: 0,
                    bytes_per_row: Some(padded),
                    rows_per_image: Some(size.height),
                },
            },
            size,
        );
        self.queue.submit([enc.finish()]);
        let slice = buf.slice(..);
        let (tx, rx) = crossbeam_channel::bounded(1);
        slice.map_async(wgpu::MapMode::Read, move |r| {
            let _ = tx.send(r);
        });
        self.device
            .poll(wgpu::PollType::wait_indefinitely())
            .map_err(|e| anyhow::anyhow!("GPU poll failed: {e}"))?;
        rx.recv()
            .context("GPU readback lost")?
            .map_err(|e| anyhow::anyhow!("GPU readback failed: {e}"))?;
        let view = slice
            .get_mapped_range()
            .map_err(|e| anyhow::anyhow!("GPU map failed: {e:?}"))?;
        let mut out = Vec::with_capacity((row * size.height) as usize);
        for y in 0..size.height as usize {
            let s = y * padded as usize;
            out.extend_from_slice(&view[s..s + row as usize]);
        }
        drop(view);
        buf.unmap();
        Ok(out)
    }
}

type Key = (u32, u32, wgpu::TextureFormat);

/// Frames a texture size may go unused before its spare textures are freed.
pub const IDLE_FRAMES: u64 = 60;

/// Reuses textures between frames. Everything taken during a frame goes back
/// to the free list with [`TexPool::end_frame`]. A size keeps as many
/// textures as it ever needed at once, so a steady scene allocates nothing,
/// however many layers or sizes it has. Sizes nobody asked for in
/// [`IDLE_FRAMES`] frames are freed.
#[derive(Default)]
pub struct TexPool {
    /// Spare textures per size, with the last frame that used the size.
    free: HashMap<Key, (u64, Vec<wgpu::Texture>)>,
    used: Vec<(Key, wgpu::Texture)>,
    frame: u64,
}

impl TexPool {
    pub fn take(
        &mut self,
        gpu: &Gpu,
        w: u32,
        h: u32,
        format: wgpu::TextureFormat,
    ) -> wgpu::Texture {
        let key = (w.max(1), h.max(1), format);
        let tex = self
            .free
            .get_mut(&key)
            .and_then(|(_, spare)| spare.pop())
            .unwrap_or_else(|| gpu.texture(key.0, key.1, format));
        self.used.push((key, tex.clone()));
        tex
    }

    pub fn end_frame(&mut self) {
        self.frame += 1;
        for (k, t) in self.used.drain(..) {
            let (seen, spare) = self.free.entry(k).or_default();
            *seen = self.frame;
            spare.push(t);
        }
        let now = self.frame;
        self.free.retain(|_, (seen, _)| now - *seen < IDLE_FRAMES);
    }
}

pub const SLOT: u64 = 256;
const CHUNK: u64 = 64 * 1024;

/// Uniform data for one frame, packed into a few big buffers.
#[derive(Default)]
pub struct Arena {
    chunks: Vec<(wgpu::Buffer, Vec<u8>)>,
    current: usize,
}

impl Arena {
    /// Stores `data` (≤ 256 bytes) and returns where it lives.
    pub fn push(&mut self, gpu: &Gpu, data: &[u8]) -> (wgpu::Buffer, u64) {
        debug_assert!(data.len() as u64 <= SLOT);
        if self.current >= self.chunks.len()
            || self.chunks[self.current].1.len() as u64 + SLOT > CHUNK
        {
            if self.current < self.chunks.len() && !self.chunks[self.current].1.is_empty() {
                self.current += 1;
            }
            if self.current >= self.chunks.len() {
                let buf = gpu.device.create_buffer(&wgpu::BufferDescriptor {
                    label: Some("uniforms"),
                    size: CHUNK,
                    usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
                    mapped_at_creation: false,
                });
                self.chunks.push((buf, Vec::with_capacity(CHUNK as usize)));
            }
        }
        let (buf, bytes) = &mut self.chunks[self.current];
        let offset = bytes.len() as u64;
        bytes.extend_from_slice(data);
        bytes.resize((offset + SLOT) as usize, 0);
        (buf.clone(), offset)
    }

    /// Uploads this frame's uniforms. Call right before `queue.submit`.
    pub fn flush(&mut self, gpu: &Gpu) {
        for (buf, bytes) in &mut self.chunks {
            if !bytes.is_empty() {
                gpu.queue.write_buffer(buf, 0, bytes);
                bytes.clear();
            }
        }
        self.current = 0;
    }
}
