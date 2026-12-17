//! Framewave GPU renderer: decodes clips, runs effect and transition
//! plugins, composites layers and feeds the encoder. Headless, so the same
//! code serves the desktop preview, the CLI and AI agents.

pub mod beat;
mod blur;
mod edt;
pub mod export;
pub mod gpu;
mod lru;
pub mod media;
pub mod pipes;
pub mod render;
pub mod shaders;
pub mod shake;
pub mod shape;
pub mod shutter;
pub mod text;

use std::path::Path;

use anyhow::Result;

pub use export::{ExportOptions, ExportReport, export};
pub use render::{RenderOptions, Renderer};

/// Writes RGBA pixels as a PNG file.
pub fn write_png(out: &Path, w: u32, h: u32, rgba: &[u8]) -> Result<()> {
    if let Some(dir) = out.parent().filter(|d| !d.as_os_str().is_empty()) {
        std::fs::create_dir_all(dir)?;
    }
    let file = std::io::BufWriter::new(std::fs::File::create(out)?);
    let mut enc = png::Encoder::new(file, w, h);
    enc.set_color(png::ColorType::Rgba);
    enc.set_depth(png::BitDepth::Eight);
    let mut writer = enc.write_header()?;
    writer.write_image_data(rgba)?;
    writer.finish()?;
    Ok(())
}
