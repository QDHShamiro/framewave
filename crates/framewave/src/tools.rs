//! One table of commands. It generates the CLI subcommands, the MCP tools
//! (name, description, JSON schema) and the dispatch, so the CLI and the
//! MCP server can never drift apart.

use std::io::Read;

use anyhow::{Result, anyhow, bail};
use fw_core::Op;
use schemars::JsonSchema;
use serde::Deserialize;
use serde_json::{Value, json};

use crate::{
    ai, animate, camera, duck, edit, html, markers, media, meta, motion_blur, pro, ramp, setup,
    shape, sound, sticker, vision,
};

macro_rules! tools {
    ($( $Variant:ident($Args:ty) => $name:literal, $func:path; )*) => {
        #[derive(Debug, clap::Subcommand)]
        pub enum Tool {
            $( #[command(name = $name, allow_negative_numbers = true)] $Variant($Args), )*
        }

        impl Tool {
            pub fn name(&self) -> &'static str {
                match self { $( Tool::$Variant(_) => $name, )* }
            }
            pub fn run(self) -> Result<Value> {
                match self { $( Tool::$Variant(a) => $func(a), )* }
            }
        }

        /// Runs a tool by name with JSON arguments (MCP `tools/call`).
        pub fn call(name: &str, args: Value) -> Result<Value> {
            let args = if args.is_null() { json!({}) } else { args };
            match name {
                $( $name => {
                    let a: $Args = serde_json::from_value(args)
                        .map_err(|e| anyhow!("bad arguments for {}: {e}", $name))?;
                    $func(a)
                } )*
                _ => bail!("unknown tool '{name}'; call tools/list"),
            }
        }

        /// MCP tool list: name, description and input schema per tool.
        pub fn list() -> Vec<Value> {
            vec![ $( definition::<$Args>($name), )* ]
        }
    };
}

tools! {
    New(edit::NewArgs) => "new", edit::new;
    Info(edit::InfoArgs) => "info", edit::info;
    Validate(edit::ValidateArgs) => "validate", edit::validate;
    Undo(edit::UndoArgs) => "undo", edit::undo;
    Redo(edit::RedoArgs) => "redo", edit::redo;
    Add(edit::AddArgs) => "add", edit::add;
    Text(edit::TextArgs) => "text", edit::text;
    Shape(shape::ShapeArgs) => "shape", shape::shape;
    Sticker(sticker::StickerArgs) => "sticker", sticker::sticker;
    Stickers(sticker::StickersArgs) => "stickers", sticker::stickers;
    Split(edit::SplitArgs) => "split", edit::split;
    Trim(edit::TrimArgs) => "trim", edit::trim;
    Move(edit::MoveArgs) => "move", edit::move_clip;
    Delete(edit::DeleteArgs) => "delete", edit::delete;
    Cut(edit::CutArgs) => "cut", edit::cut;
    Set(edit::SetArgs) => "set", edit::set;
    Keyframe(edit::KeyframeArgs) => "keyframe", edit::keyframe;
    Animate(animate::AnimateArgs) => "animate", animate::animate;
    Punch(camera::PunchArgs) => "punch", camera::punch;
    Shake(camera::ShakeArgs) => "shake", camera::shake;
    MotionBlur(motion_blur::MotionBlurArgs) => "motion-blur", motion_blur::motion_blur;
    Ramp(ramp::RampArgs) => "ramp", ramp::ramp;
    Html(html::HtmlArgs) => "html", html::html;
    Slip(pro::SlipArgs) => "slip", pro::slip;
    Roll(pro::RollArgs) => "roll", pro::roll;
    Style(pro::StyleArgs) => "style", pro::style;
    Detach(pro::DetachArgs) => "detach", pro::detach;
    Effect(edit::EffectArgs) => "effect", edit::effect;
    Transition(edit::TransitionArgs) => "transition", edit::transition;
    Apply(edit::ApplyArgs) => "apply", edit::apply;
    Probe(media::ProbeArgs) => "probe", media::probe;
    Frame(media::FrameArgs) => "frame", media::frame;
    Sheet(media::SheetArgs) => "sheet", media::sheet;
    Render(media::RenderArgs) => "render", media::render;
    Proxy(edit::ProxyArgs) => "proxy", media::proxy;
    Silence(ai::SilenceArgs) => "silence", ai::silence;
    Sfx(sound::SfxArgs) => "sfx", sound::sfx;
    Duck(duck::DuckArgs) => "duck", duck::duck;
    Loudness(sound::LoudnessArgs) => "loudness", sound::loudness;
    Transcribe(ai::TranscribeArgs) => "transcribe", ai::transcribe;
    Transcript(ai::TranscriptArgs) => "transcript", ai::transcript;
    CutWords(ai::CutWordsArgs) => "cut-words", ai::cut_words;
    Captions(ai::CaptionsArgs) => "captions", ai::captions;
    Beats(ai::BeatsArgs) => "beats", ai::beats;
    Markers(markers::MarkersArgs) => "markers", markers::markers;
    Beatcut(ai::BeatcutArgs) => "beatcut", ai::beatcut;
    Reframe(ai::ReframeArgs) => "reframe", ai::reframe;
    Face(vision::FaceArgs) => "face", vision::face;
    Look(ai::LookArgs) => "look", ai::look;
    Enhance(crate::enhance::EnhanceArgs) => "enhance", crate::enhance::enhance;
    Social(ai::SocialArgs) => "social", ai::social;
    Plugins(meta::PluginsArgs) => "plugins", meta::plugins;
    PluginNew(meta::PluginNewArgs) => "plugin-new", meta::plugin_new;
    PluginCheck(meta::PluginCheckArgs) => "plugin-check", meta::plugin_check;
    Schema(meta::SchemaArgs) => "schema", meta::schema;
    Doctor(meta::DoctorArgs) => "doctor", meta::doctor;
    Setup(setup::SetupArgs) => "setup", setup::setup;
}

/// Tool description = the doc comment of its argument struct.
fn definition<T: JsonSchema>(name: &str) -> Value {
    let mut schema = serde_json::to_value(schemars::schema_for!(T)).unwrap_or_else(|_| json!({}));
    let description = schema
        .get("description")
        .and_then(Value::as_str)
        .unwrap_or("")
        .to_string();
    if let Some(o) = schema.as_object_mut() {
        for k in ["description", "title", "$schema"] {
            o.remove(k);
        }
        o.entry("properties").or_insert_with(|| json!({}));
    }
    json!({
        "name": name,
        "description": description,
        "inputSchema": schema,
        "annotations": annotations(name),
    })
}

/// Tools that only look: they never change a project (`frame` and `sheet`
/// write a picture, `face` a cache next to it).
pub const READ_ONLY: &[&str] = &[
    "info",
    "validate",
    "probe",
    "frame",
    "sheet",
    "transcript",
    "stickers",
    "face",
    "loudness",
    "plugins",
    "plugin-check",
    "schema",
    "doctor",
];

/// MCP hints so clients can decide what needs a confirmation. Project edits
/// are not destructive: every one of them can be undone. `render` may replace
/// an existing output file. Only `setup` and `sticker` reach the network:
/// `setup` downloads a checked model, `sticker` fetches emoji that are not
/// built in.
fn annotations(name: &str) -> Value {
    let read_only = READ_ONLY.contains(&name);
    json!({
        "readOnlyHint": read_only,
        "destructiveHint": name == "render",
        "idempotentHint": read_only,
        "openWorldHint": name == "setup" || name == "sticker",
    })
}

/// A list of edit ops. On the command line: JSON text, `@file.json` or `-`
/// for stdin. One op object is fine too.
#[derive(Debug, Clone, Deserialize, JsonSchema)]
#[serde(transparent)]
pub struct OpList(pub Vec<Op>);

pub fn parse_ops(s: &str) -> Result<OpList, String> {
    let text = if s == "-" {
        let mut t = String::new();
        std::io::stdin()
            .read_to_string(&mut t)
            .map_err(|e| e.to_string())?;
        t
    } else if let Some(f) = s.strip_prefix('@') {
        std::fs::read_to_string(f).map_err(|e| format!("cannot read {f}: {e}"))?
    } else {
        s.to_string()
    };
    let v: Value = serde_json::from_str(&text).map_err(|e| format!("ops are not JSON: {e}"))?;
    let v = if v.is_object() {
        Value::Array(vec![v])
    } else {
        v
    };
    serde_json::from_value(v).map_err(|e| format!("bad op: {e} (see `framewave schema ops`)"))
}

/// Any JSON value; plain text that is not JSON becomes a string.
pub fn parse_json(s: &str) -> Result<Value, String> {
    Ok(serde_json::from_str(s).unwrap_or_else(|_| Value::String(s.to_string())))
}

/// `name=value` plugin parameter.
#[derive(Debug, Clone, Deserialize)]
#[serde(try_from = "String")]
pub struct Kv(pub String, pub f64);

impl TryFrom<String> for Kv {
    type Error = String;
    fn try_from(s: String) -> Result<Self, String> {
        parse_kv(&s)
    }
}

pub fn parse_kv(s: &str) -> Result<Kv, String> {
    let (k, v) = s
        .split_once('=')
        .ok_or_else(|| format!("'{s}' should look like name=value"))?;
    let v: f64 = v
        .trim()
        .parse()
        .map_err(|_| format!("'{v}' in '{s}' is not a number"))?;
    Ok(Kv(k.trim().to_string(), v))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn negative_numbers_are_values_not_flags() {
        #[derive(clap::Parser)]
        struct Cli {
            #[command(subcommand)]
            tool: Tool,
        }
        use clap::Parser;
        for args in [
            &[
                "fw",
                "keyframe",
                "p.fw.json",
                "c1",
                "transform.x",
                "--t",
                "1",
                "--v",
                "-160",
            ][..],
            &[
                "fw",
                "text",
                "p.fw.json",
                "hi",
                "--x",
                "-640",
                "--y",
                "-400",
            ],
            &["fw", "set", "p.fw.json", "c1", "transform.rotation", "-4"],
            &["fw", "slip", "p.fw.json", "c1", "-0.5"],
        ] {
            let r = Cli::try_parse_from(args);
            assert!(r.is_ok(), "{args:?}: {}", r.err().unwrap());
        }
    }

    #[test]
    fn every_tool_has_description_and_object_schema() {
        let tools = list();
        assert!(tools.len() >= 30);
        for t in &tools {
            let name = t["name"].as_str().unwrap();
            assert!(
                t["description"].as_str().is_some_and(|d| d.len() > 15),
                "{name} needs a doc comment"
            );
            assert_eq!(t["inputSchema"]["type"], "object", "{name}");
        }
    }

    #[test]
    fn ops_parse_from_text() {
        let ops = parse_ops(r#"{"op":"split_all","at":2}"#).unwrap();
        assert_eq!(ops.0.len(), 1);
        assert!(parse_ops(r#"[{"op":"nope"}]"#).is_err());
        assert_eq!(parse_kv("amount = 0.5").unwrap().1, 0.5);
        assert!(parse_kv("amount").is_err());
    }

    #[test]
    fn unknown_tool_and_bad_args_are_clear() {
        assert!(
            call("nope", json!({}))
                .unwrap_err()
                .to_string()
                .contains("unknown tool")
        );
        let e = call("split", json!({ "at": 1 })).unwrap_err().to_string();
        assert!(e.contains("bad arguments for split"), "{e}");
    }
}
