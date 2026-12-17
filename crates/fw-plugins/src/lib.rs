//! Plugins are folders: `plugin.toml` + a WGSL shader. Drop one into
//! `~/.framewave/plugins/` or `<project>/plugins/` and it is picked up on the
//! next render, no rebuild needed. See `docs/plugins.md`.

use std::collections::BTreeMap;
use std::fmt::Write;
use std::path::{Path, PathBuf};

use anyhow::{Context, Result, bail};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

mod builtin {
    include!(concat!(env!("OUT_DIR"), "/builtin.rs"));
}

pub const MAX_PARAMS: usize = 16;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum PluginKind {
    /// Changes one picture: `fn effect(uv: vec2<f32>) -> vec4<f32>`.
    Effect,
    /// Blends two pictures: `fn transition(uv: vec2<f32>, progress: f32) -> vec4<f32>`.
    Transition,
}

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
pub struct Manifest {
    pub id: String,
    #[serde(default)]
    pub name: String,
    pub kind: PluginKind,
    #[serde(default)]
    pub description: String,
    #[serde(default = "default_shader")]
    pub shader: String,
    #[serde(default, rename = "param")]
    pub params: Vec<Param>,
    /// Search words for the effect browser.
    #[serde(default)]
    pub tags: Vec<String>,
}

fn default_shader() -> String {
    "shader.wgsl".into()
}

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
pub struct Param {
    pub id: String,
    #[serde(default)]
    pub label: String,
    #[serde(default)]
    pub default: f64,
    #[serde(default)]
    pub min: Option<f64>,
    #[serde(default)]
    pub max: Option<f64>,
}

#[derive(Debug, Clone)]
pub struct Plugin {
    pub manifest: Manifest,
    /// User WGSL code (without the generated header).
    pub source: String,
    /// Where it came from: `builtin` or a folder path.
    pub origin: String,
}

impl Plugin {
    pub fn parse(toml_text: &str, source: String, origin: String) -> Result<Plugin> {
        let manifest: Manifest =
            toml::from_str(toml_text).with_context(|| format!("{origin}: bad plugin.toml"))?;
        if manifest.id.is_empty()
            || !manifest
                .id
                .chars()
                .all(|c| c.is_ascii_alphanumeric() || c == '_' || c == '-')
        {
            bail!("{origin}: plugin id must be letters, digits, - or _");
        }
        if manifest.params.len() > MAX_PARAMS {
            bail!("{origin}: at most {MAX_PARAMS} params");
        }
        for p in &manifest.params {
            if !p.id.chars().all(|c| c.is_ascii_alphanumeric() || c == '_')
                || p.id.starts_with(|c: char| c.is_ascii_digit())
            {
                bail!(
                    "{origin}: param id {} must be a WGSL identifier (letters, digits, _)",
                    p.id
                );
            }
        }
        let needed = match manifest.kind {
            PluginKind::Effect => "fn effect(",
            PluginKind::Transition => "fn transition(",
        };
        if !source.contains(needed) {
            bail!("{origin}: shader must define `{needed}...`");
        }
        Ok(Plugin {
            manifest,
            source,
            origin,
        })
    }

    pub fn load_dir(dir: &Path) -> Result<Plugin> {
        let toml_text = std::fs::read_to_string(dir.join("plugin.toml"))?;
        let manifest: Manifest = toml::from_str(&toml_text)
            .with_context(|| format!("{}: bad plugin.toml", dir.display()))?;
        let source = std::fs::read_to_string(dir.join(&manifest.shader))
            .with_context(|| format!("{}: missing {}", dir.display(), manifest.shader))?;
        Plugin::parse(&toml_text, source, dir.display().to_string())
    }

    pub fn id(&self) -> &str {
        &self.manifest.id
    }

    /// Param values in slot order, filled with defaults and clamped.
    pub fn param_values(&self, given: &dyn Fn(&str) -> Option<f64>) -> [f32; MAX_PARAMS] {
        let mut out = [0f32; MAX_PARAMS];
        for (i, p) in self.manifest.params.iter().enumerate() {
            let mut v = given(&p.id).unwrap_or(p.default);
            if let Some(lo) = p.min {
                v = v.max(lo);
            }
            if let Some(hi) = p.max {
                v = v.min(hi);
            }
            out[i] = v as f32;
        }
        out
    }

    /// Full WGSL module: generated header + plugin code + entry points.
    pub fn wgsl(&self) -> String {
        let mut s = String::from(HEADER);
        for (i, p) in self.manifest.params.iter().enumerate() {
            let comp = ["x", "y", "z", "w"][i % 4];
            let _ = writeln!(
                s,
                "fn p_{}() -> f32 {{ return fw_params[{}].{comp}; }}",
                p.id,
                i / 4
            );
        }
        s.push_str("\n// ---- plugin code ----\n");
        s.push_str(&self.source);
        s.push_str("\n// ---- entry ----\n");
        match self.manifest.kind {
            PluginKind::Effect => s.push_str(
                "@fragment fn fw_fs(v: FwVOut) -> @location(0) vec4<f32> { return effect(v.uv); }\n",
            ),
            PluginKind::Transition => s.push_str(
                "@fragment fn fw_fs(v: FwVOut) -> @location(0) vec4<f32> { return transition(v.uv, fw.progress); }\n",
            ),
        }
        s
    }
}

/// Everything a plugin shader can use. Textures hold premultiplied RGBA.
pub const HEADER: &str = r#"// ---- framewave header ----
struct Fw {
    size: vec2<f32>,     // output size in pixels
    time: f32,           // seconds since the clip (or transition) started
    progress: f32,       // 0..1 through the clip or transition
    duration: f32,       // clip or transition length in seconds
    seed: f32,           // stable random number per clip
    beat: f32,           // 0..1 from one "beat"/"downbeat" marker to the next, else 0
    bar: f32,            // 0..1 from one "downbeat" marker to the next, else 0
};
@group(0) @binding(0) var<uniform> fw: Fw;
@group(0) @binding(1) var<uniform> fw_params: array<vec4<f32>, 4>;
@group(0) @binding(2) var fw_src: texture_2d<f32>;
@group(0) @binding(3) var fw_src_b: texture_2d<f32>;
@group(0) @binding(4) var fw_samp: sampler;

fn sample(uv: vec2<f32>) -> vec4<f32> { return textureSampleLevel(fw_src, fw_samp, uv, 0.0); }
fn sample_a(uv: vec2<f32>) -> vec4<f32> { return textureSampleLevel(fw_src, fw_samp, uv, 0.0); }
fn sample_b(uv: vec2<f32>) -> vec4<f32> { return textureSampleLevel(fw_src_b, fw_samp, uv, 0.0); }
fn hash11(x: f32) -> f32 { return fract(sin(x * 127.1 + fw.seed * 311.7) * 43758.5453); }
fn hash21(p: vec2<f32>) -> f32 { return fract(sin(dot(p, vec2<f32>(127.1, 311.7)) + fw.seed) * 43758.5453); }
fn noise11(x: f32) -> f32 {
    let i = floor(x);
    let f = fract(x);
    let u = f * f * (3.0 - 2.0 * f);
    return mix(hash11(i), hash11(i + 1.0), u) * 2.0 - 1.0;
}
fn luma(c: vec3<f32>) -> f32 { return dot(c, vec3<f32>(0.2126, 0.7152, 0.0722)); }
fn px() -> vec2<f32> { return 1.0 / fw.size; }
// Folds a uv that left 0..1 back in like a mirror, so pushed samples show
// the picture reflected instead of wrapped round or smeared at the edge.
fn fw_mirror(uv: vec2<f32>) -> vec2<f32> {
    let m = uv - 2.0 * floor(uv * 0.5);
    return vec2<f32>(1.0) - abs(vec2<f32>(1.0) - m);
}

struct FwVOut { @builtin(position) pos: vec4<f32>, @location(0) uv: vec2<f32> };
@vertex fn fw_vs(@builtin(vertex_index) i: u32) -> FwVOut {
    let x = f32((i << 1u) & 2u);
    let y = f32(i & 2u);
    var o: FwVOut;
    o.pos = vec4<f32>(x * 2.0 - 1.0, 1.0 - y * 2.0, 0.0, 1.0);
    o.uv = vec2<f32>(x, y);
    return o;
}
"#;

/// All plugins, later sources overriding earlier ones with the same id:
/// built-in, then `~/.framewave/plugins`, then `extra` folders in order.
#[derive(Debug, Clone, Default)]
pub struct Registry {
    pub plugins: BTreeMap<String, Plugin>,
    /// Plugin folders that failed to load, with the reason.
    pub errors: Vec<String>,
}

impl Registry {
    pub fn builtin() -> Registry {
        let mut r = Registry::default();
        for (name, toml_text, src) in builtin::BUILTIN {
            match Plugin::parse(toml_text, src.to_string(), format!("builtin:{name}")) {
                Ok(p) => {
                    r.plugins.insert(p.id().to_string(), p);
                }
                Err(e) => r.errors.push(format!("{e:#}")),
            }
        }
        r
    }

    /// Built-ins plus every plugin folder on disk.
    pub fn load(extra: &[PathBuf]) -> Registry {
        let mut r = Registry::builtin();
        let mut dirs = Vec::new();
        if let Some(home) = std::env::var_os("USERPROFILE").or_else(|| std::env::var_os("HOME")) {
            dirs.push(PathBuf::from(home).join(".framewave").join("plugins"));
        }
        if let Some(p) = std::env::var_os("FRAMEWAVE_PLUGINS") {
            dirs.extend(std::env::split_paths(&p));
        }
        dirs.extend(extra.iter().cloned());
        for d in dirs {
            r.scan(&d);
        }
        r
    }

    pub fn scan(&mut self, dir: &Path) {
        let Ok(entries) = std::fs::read_dir(dir) else {
            return;
        };
        let mut paths: Vec<PathBuf> = entries.filter_map(|e| e.ok().map(|e| e.path())).collect();
        paths.sort();
        for p in paths {
            if !p.join("plugin.toml").exists() {
                continue;
            }
            match Plugin::load_dir(&p) {
                Ok(pl) => {
                    self.plugins.insert(pl.id().to_string(), pl);
                }
                Err(e) => self.errors.push(format!("{e:#}")),
            }
        }
    }

    pub fn get(&self, id: &str) -> Option<&Plugin> {
        self.plugins.get(id)
    }

    pub fn of_kind(&self, kind: PluginKind) -> impl Iterator<Item = &Plugin> {
        self.plugins
            .values()
            .filter(move |p| p.manifest.kind == kind)
    }

    /// Plain list for `framewave plugins` and the MCP tool.
    pub fn describe(&self) -> serde_json::Value {
        serde_json::Value::Array(
            self.plugins
                .values()
                .map(|p| {
                    serde_json::json!({
                        "id": p.manifest.id,
                        "kind": p.manifest.kind,
                        "name": p.manifest.name,
                        "description": p.manifest.description,
                        "params": p.manifest.params,
                        "origin": p.origin,
                    })
                })
                .collect(),
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn builtins_load() {
        let r = Registry::builtin();
        assert!(r.errors.is_empty(), "{:?}", r.errors);
        assert!(r.get("shake").is_some());
        assert!(r.get("flash").is_some());
    }

    #[test]
    fn param_accessors_generated() {
        let p = Plugin::parse(
            "id='x'\nkind='effect'\n[[param]]\nid='amount'\ndefault=0.5\nmax=1.0\n",
            "fn effect(uv: vec2<f32>) -> vec4<f32> { return sample(uv) * p_amount(); }".into(),
            "test".into(),
        )
        .unwrap();
        assert!(
            p.wgsl()
                .contains("fn p_amount() -> f32 { return fw_params[0].x; }")
        );
        let v = p.param_values(&|_| Some(3.0));
        assert_eq!(v[0], 1.0);
    }

    #[test]
    fn rejects_missing_entry() {
        assert!(
            Plugin::parse(
                "id='x'\nkind='transition'\n",
                "fn effect(uv: vec2<f32>) -> vec4<f32> { return vec4<f32>(0.0); }".into(),
                "t".into()
            )
            .is_err()
        );
    }
}

/// Compiles and validates a plugin's shader without a GPU. Returns a readable
/// error with line numbers, so plugin authors (and AI agents) can fix it.
pub fn check(plugin: &Plugin) -> Result<()> {
    let src = plugin.wgsl();
    let module = naga::front::wgsl::parse_str(&src)
        .map_err(|e| anyhow::anyhow!("{}: {}", plugin.origin, e.emit_to_string(&src)))?;
    let mut v = naga::valid::Validator::new(
        naga::valid::ValidationFlags::all(),
        naga::valid::Capabilities::default(),
    );
    v.validate(&module)
        .map_err(|e| anyhow::anyhow!("{}: {}", plugin.origin, e.emit_to_string(&src)))?;
    Ok(())
}

#[cfg(test)]
mod shader_tests {
    #[test]
    fn all_builtin_shaders_compile() {
        let r = super::Registry::builtin();
        let mut errs = Vec::new();
        for p in r.plugins.values() {
            if let Err(e) = super::check(p) {
                errs.push(format!("{e:#}"));
            }
        }
        assert!(errs.is_empty(), "{}", errs.join("\n\n"));
        assert!(r.plugins.len() >= 18);
    }
}
