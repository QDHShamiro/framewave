//! MCP server over stdio (JSON-RPC 2.0, one message per line). Every CLI
//! command is a tool with the same arguments. `frame` and `sheet` also
//! return the picture, so the agent can see its edit.

use std::io::{BufRead, Write};
use std::panic::AssertUnwindSafe;
use std::sync::atomic::Ordering;

use anyhow::Result;
use base64::Engine;
use serde_json::{Value, json};

const VERSIONS: &[&str] = &["2025-11-25", "2025-06-18", "2025-03-26", "2024-11-05"];

const INSTRUCTIONS: &str = "Framewave edits videos through a project file (*.fw.json). \
Times are seconds. Media paths are relative to the project folder. Work loop: \
1) `new` with the media (or `info` on an existing project) - `info` is a short \
text view, read it instead of the JSON. 2) Edit with the small tools (split, trim, \
cut, text, shape, effect, transition) or many ops at once with `apply`. Smart helpers: \
silence, transcribe + cut-words, captions, reframe (vertical), beats, beatcut, \
look, social (all-in-one). 3) Check with `sheet` (one image of the whole edit) or \
`frame` before rendering. 4) `render`. Every edit can be undone with `undo`.";

pub fn serve() -> Result<()> {
    crate::media::QUIET.store(true, Ordering::Relaxed);
    let stdin = std::io::stdin();
    let mut out = std::io::stdout().lock();
    for line in stdin.lock().lines() {
        let line = line?;
        if line.trim().is_empty() {
            continue;
        }
        let reply = match serde_json::from_str::<Value>(&line) {
            Ok(msg) => handle(&msg),
            Err(e) => Some(error(Value::Null, -32700, &format!("parse error: {e}"))),
        };
        if let Some(r) = reply {
            writeln!(out, "{}", serde_json::to_string(&r)?)?;
            out.flush()?;
        }
    }
    Ok(())
}

/// Answers one message; notifications get no answer.
pub fn handle(msg: &Value) -> Option<Value> {
    let id = msg.get("id")?.clone();
    let method = msg["method"].as_str().unwrap_or("");
    let params = &msg["params"];
    let result = match method {
        "initialize" => {
            let asked = params["protocolVersion"].as_str().unwrap_or("");
            let version = VERSIONS
                .iter()
                .find(|v| **v == asked)
                .copied()
                .unwrap_or(VERSIONS[1]);
            json!({
                "protocolVersion": version,
                "capabilities": { "tools": { "listChanged": false } },
                "serverInfo": { "name": "framewave", "version": env!("CARGO_PKG_VERSION") },
                "instructions": INSTRUCTIONS,
            })
        }
        "ping" => json!({}),
        "tools/list" => json!({ "tools": crate::tools::list() }),
        "tools/call" => call(params),
        _ => return Some(error(id, -32601, &format!("method not found: {method}"))),
    };
    Some(json!({ "jsonrpc": "2.0", "id": id, "result": result }))
}

fn call(params: &Value) -> Value {
    let name = params["name"].as_str().unwrap_or("").to_string();
    let args = params.get("arguments").cloned().unwrap_or(Value::Null);
    let run = std::panic::catch_unwind(AssertUnwindSafe(|| crate::tools::call(&name, args)));
    let (text, is_error, value) = match run {
        Ok(Ok(v)) => (
            match &v {
                Value::String(s) => s.clone(),
                v => serde_json::to_string(v).unwrap_or_default(),
            },
            false,
            Some(v),
        ),
        Ok(Err(e)) => (format!("error: {e:#}"), true, None),
        Err(_) => (
            format!("error: {name} crashed; the project file was not changed by the failed step"),
            true,
            None,
        ),
    };
    let mut content = vec![json!({ "type": "text", "text": text })];
    if let Some(img) = value
        .as_ref()
        .filter(|_| name == "frame" || name == "sheet")
        .and_then(image)
    {
        content.push(img);
    }
    json!({ "content": content, "isError": is_error })
}

/// PNG written by `frame`/`sheet` as MCP image content (skipped when huge).
fn image(v: &Value) -> Option<Value> {
    let bytes = std::fs::read(v["out"].as_str()?).ok()?;
    if bytes.len() > 4 << 20 {
        return None;
    }
    let data = base64::engine::general_purpose::STANDARD.encode(bytes);
    Some(json!({ "type": "image", "data": data, "mimeType": "image/png" }))
}

fn error(id: Value, code: i64, message: &str) -> Value {
    json!({ "jsonrpc": "2.0", "id": id, "error": { "code": code, "message": message } })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn handshake_and_list() {
        let r = handle(&json!({"jsonrpc":"2.0","id":1,"method":"initialize","params":{"protocolVersion":"2025-06-18"}})).unwrap();
        assert_eq!(r["result"]["protocolVersion"], "2025-06-18");
        assert!(handle(&json!({"jsonrpc":"2.0","method":"notifications/initialized"})).is_none());
        let r = handle(&json!({"jsonrpc":"2.0","id":2,"method":"tools/list"})).unwrap();
        assert!(
            r["result"]["tools"]
                .as_array()
                .unwrap()
                .iter()
                .any(|t| t["name"] == "cut-words")
        );
        let r = handle(&json!({"jsonrpc":"2.0","id":3,"method":"nope"})).unwrap();
        assert_eq!(r["error"]["code"], -32601);
    }

    #[test]
    fn tools_carry_safety_hints() {
        let tools = crate::tools::list();
        let hint = |name: &str, key: &str| {
            tools
                .iter()
                .find(|t| t["name"] == name)
                .unwrap_or_else(|| panic!("no tool {name}"))["annotations"][key]
                .as_bool()
                .unwrap()
        };
        for name in crate::tools::READ_ONLY {
            assert!(hint(name, "readOnlyHint"), "{name}");
        }
        assert!(!hint("add", "readOnlyHint"));
        assert!(!hint("delete", "destructiveHint"), "edits can be undone");
        assert!(hint("render", "destructiveHint"));
        // Only `setup` (checked model downloads) and `sticker` (emoji that
        // are not built in) go online.
        for t in &tools {
            let online = t["name"] == "setup" || t["name"] == "sticker";
            assert_eq!(t["annotations"]["openWorldHint"], online, "{}", t["name"]);
        }
    }

    #[test]
    fn tool_errors_are_results_not_crashes() {
        let r = handle(&json!({"jsonrpc":"2.0","id":4,"method":"tools/call","params":{"name":"info","arguments":{"project":"missing.fw.json"}}})).unwrap();
        assert_eq!(r["result"]["isError"], true);
        assert!(
            r["result"]["content"][0]["text"]
                .as_str()
                .unwrap()
                .contains("not found")
        );
    }
}
