//! `setup`: installs the optional models some tools use. Every download is
//! checked against a pinned size and SHA-256 before it is kept.

use anyhow::{Result, bail};
use clap::Args;
use fw_vision::models;
use schemars::JsonSchema;
use serde::Deserialize;
use serde_json::{Value, json};

/// Installs an optional model (the only tool that goes online). `face`
/// downloads the YuNet face detector (230 KB, MIT) that `face` and
/// `reframe --faces` use; `list` shows every target and whether it is
/// installed. Models live in FRAMEWAVE_HOME/models (default
/// ~/.framewave/models).
#[derive(Debug, Args, Deserialize, JsonSchema)]
pub struct SetupArgs {
    /// What to set up: `face` or `list`.
    pub what: String,
    /// Model variant for targets that have several; `face` has one model and
    /// ignores it.
    #[arg(long)]
    pub model: Option<String>,
    /// Download again even when a valid copy is installed.
    #[arg(long)]
    #[serde(default)]
    pub force: bool,
}

pub fn setup(a: SetupArgs) -> Result<Value> {
    match a.what.as_str() {
        "face" => {
            let r = models::install("face", a.force)?;
            Ok(json!({
                "file": r.file,
                "bytes": r.bytes,
                "sha256": r.sha256,
                "licence": r.licence,
                "notice": r.notice,
                "downloaded": r.downloaded,
            }))
        }
        "list" => Ok(
            json!({ "targets": [target("face", "face finder for `face` and `reframe --faces`")] }),
        ),
        other => bail!("unknown setup target {other:?}: valid names are face, list"),
    }
}

/// One `list` entry for a model target.
fn target(id: &str, used_by: &str) -> Value {
    let (installed, problem) = match models::path(id) {
        Ok(_) => (true, None),
        Err(e) => (false, Some(format!("{e:#}"))),
    };
    let spec = models::spec(id).ok();
    json!({
        "name": id,
        "for": used_by,
        "installed": installed,
        "problem": problem,
        "bytes": spec.map(|s| s.bytes),
        "licence": spec.map(|s| s.licence),
    })
}
