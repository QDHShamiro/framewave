//! Plugins, schemas and the system check.

use std::path::PathBuf;

use anyhow::{Context, Result, bail};
use clap::Args;
use fw_plugins::{Plugin, Registry};
use schemars::JsonSchema;
use serde::Deserialize;
use serde_json::{Value, json};

/// List effect and transition plugins with their parameters (built-in,
/// `~/.framewave/plugins`, `FRAMEWAVE_PLUGINS` and `<project dir>/plugins`).
#[derive(Debug, Args, Deserialize, JsonSchema)]
pub struct PluginsArgs {
    /// Also load the plugins of this project's folder.
    #[arg(long)]
    pub project: Option<PathBuf>,
    /// Only `effect` or `transition`.
    #[arg(long)]
    pub kind: Option<String>,
}

pub fn plugins(a: PluginsArgs) -> Result<Value> {
    let extra: Vec<PathBuf> = a
        .project
        .iter()
        .map(|p| crate::store::base_of(p).join("plugins"))
        .collect();
    let r = Registry::load(&extra);
    let mut list = r.describe();
    if let (Some(k), Some(arr)) = (&a.kind, list.as_array_mut()) {
        arr.retain(|p| p["kind"] == k.as_str());
    }
    Ok(json!({ "plugins": list, "errors": r.errors }))
}

/// Create a new effect or transition plugin folder (plugin.toml +
/// shader.wgsl) that works right away, no rebuild. Edit the shader after.
#[derive(Debug, Args, Deserialize, JsonSchema)]
pub struct PluginNewArgs {
    /// Plugin id: lowercase letters, digits, `_`.
    pub id: String,
    /// `effect` or `transition`.
    #[arg(long, default_value = "effect")]
    #[serde(default = "effect")]
    pub kind: String,
    /// Parent folder (default `~/.framewave/plugins`).
    #[arg(long)]
    pub dir: Option<PathBuf>,
}

fn effect() -> String {
    "effect".into()
}

const EFFECT_TOML: &str = r#"id = "{id}"
name = "{name}"
kind = "effect"
description = "Describe what it does in one sentence."

[[param]]
id = "amount"
label = "Amount"
default = 1.0
min = 0.0
max = 1.0
"#;

const EFFECT_WGSL: &str = r#"// sample(uv) reads the clip, p_amount() is the parameter, fw.time the
// clip time in seconds. fw.beat and fw.bar run 0..1 through the current
// beat and bar of the project's beat markers (0 without them), and
// sample(fw_mirror(uv)) reads past an edge without seams. Colours are
// premultiplied.
fn effect(uv: vec2<f32>) -> vec4<f32> {
    let c = sample(uv);
    let inverted = vec3<f32>(c.a) - c.rgb;
    return vec4<f32>(mix(c.rgb, inverted, p_amount()), c.a);
}
"#;

const TRANSITION_TOML: &str = r#"id = "{id}"
name = "{name}"
kind = "transition"
description = "Describe what it does in one sentence."

[[param]]
id = "softness"
label = "Edge softness"
default = 0.1
min = 0.0
max = 0.5
"#;

const TRANSITION_WGSL: &str = r#"// sample_a(uv) = outgoing clip, sample_b(uv) = incoming clip,
// progress goes 0 -> 1 over the transition.
fn transition(uv: vec2<f32>, progress: f32) -> vec4<f32> {
    let d = distance(uv, vec2<f32>(0.5)) / 0.7071;
    let s = p_softness();
    let m = smoothstep(progress * (1.0 + s) - s, progress * (1.0 + s), d);
    return mix(sample_b(uv), sample_a(uv), m);
}
"#;

pub fn plugin_new(a: PluginNewArgs) -> Result<Value> {
    if a.id.is_empty()
        || !a
            .id
            .chars()
            .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '_')
    {
        bail!("plugin id may only use a-z, 0-9 and _");
    }
    let (toml, wgsl) = match a.kind.as_str() {
        "effect" => (EFFECT_TOML, EFFECT_WGSL),
        "transition" => (TRANSITION_TOML, TRANSITION_WGSL),
        k => bail!("kind must be effect or transition, not '{k}'"),
    };
    let parent = match a.dir {
        Some(d) => d,
        None => home()
            .context("no home folder")?
            .join(".framewave")
            .join("plugins"),
    };
    let dir = parent.join(&a.id);
    if dir.exists() {
        bail!("{} already exists", dir.display());
    }
    std::fs::create_dir_all(&dir)?;
    let name = a.id.replace('_', " ");
    std::fs::write(
        dir.join("plugin.toml"),
        toml.replace("{id}", &a.id).replace("{name}", &name),
    )?;
    std::fs::write(dir.join("shader.wgsl"), wgsl)?;
    let p = Plugin::load_dir(&dir)?;
    fw_plugins::check(&p)?;
    Ok(json!({
        "ok": true,
        "dir": dir.display().to_string(),
        "files": ["plugin.toml", "shader.wgsl"],
        "next": format!("edit shader.wgsl, then `framewave plugin-check {}`", dir.display()),
    }))
}

fn home() -> Option<PathBuf> {
    std::env::var_os("USERPROFILE")
        .or_else(|| std::env::var_os("HOME"))
        .map(PathBuf::from)
}

/// Check a plugin folder: manifest, parameters and shader compile, with
/// line numbers on errors. No GPU needed.
#[derive(Debug, Args, Deserialize, JsonSchema)]
pub struct PluginCheckArgs {
    /// Plugin folder (has plugin.toml).
    pub dir: PathBuf,
}

pub fn plugin_check(a: PluginCheckArgs) -> Result<Value> {
    let p = Plugin::load_dir(&a.dir)?;
    fw_plugins::check(&p)?;
    Ok(json!({ "ok": true, "id": p.id(), "kind": p.manifest.kind, "params": p.manifest.params }))
}

#[derive(Debug, Clone, Copy, clap::ValueEnum, Deserialize, JsonSchema)]
#[serde(rename_all = "lowercase")]
pub enum SchemaKind {
    Project,
    Ops,
    Tools,
}

/// JSON Schema of the project file, of the edit ops, or the tool list.
#[derive(Debug, Args, Deserialize, JsonSchema)]
pub struct SchemaArgs {
    #[arg(value_enum, default_value = "ops")]
    #[serde(default = "ops")]
    pub what: SchemaKind,
}

fn ops() -> SchemaKind {
    SchemaKind::Ops
}

pub fn schema(a: SchemaArgs) -> Result<Value> {
    Ok(match a.what {
        SchemaKind::Project => fw_core::project_schema(),
        SchemaKind::Ops => fw_core::ops_schema(),
        SchemaKind::Tools => Value::Array(crate::tools::list()),
    })
}

/// Check this PC: ffmpeg, hardware encoders, GPU, whisper and plugins.
#[derive(Debug, Args, Deserialize, JsonSchema)]
pub struct DoctorArgs {}

pub fn doctor(_: DoctorArgs) -> Result<Value> {
    let mut v = fw_media::doctor();
    v["version"] = json!(env!("CARGO_PKG_VERSION"));
    v["gpu"] = match fw_render::gpu::Gpu::new() {
        Ok(g) => json!(format!("{} ({})", g.adapter, g.backend)),
        Err(e) => json!(format!("none: {e:#}")),
    };
    v["whisper"] = json!(
        fw_ai::transcript::whisper_available()
            .then(|| fw_ai::transcript::whisper_command().join(" "))
    );
    let r = Registry::load(&[]);
    v["plugins"] = json!(r.plugins.len());
    if !r.errors.is_empty() {
        v["plugin_errors"] = json!(r.errors);
    }
    Ok(v)
}
