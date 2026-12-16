//! `framewave`: edit videos from the command line or let an AI agent do it
//! (MCP server). Projects are plain JSON files (`*.fw.json`).

mod ai;
mod edit;
mod mcp;
mod media;
mod meta;
mod store;
mod tools;

use clap::{Parser, Subcommand};
use serde_json::Value;

#[derive(Parser)]
#[command(
    name = "framewave",
    version,
    about = "Fast open source video editor for people and AI agents",
    long_about = "Fast open source video editor for people and AI agents.\n\n\
Projects are JSON files (*.fw.json); every command edits one and can be undone.\n\
Quick start:\n  framewave new edit.fw.json --media clip1.mp4 clip2.mp4\n  framewave info edit.fw.json\n  \
framewave silence edit.fw.json\n  framewave render edit.fw.json --out final.mp4\n\n\
AI agents: run `framewave mcp` as an MCP server (same commands as tools)."
)]
struct Cli {
    #[command(subcommand)]
    cmd: Command,
}

#[derive(Subcommand)]
#[allow(clippy::large_enum_variant)] // built once per run
enum Command {
    #[command(flatten)]
    Tool(tools::Tool),
    /// Run as an MCP server on stdin/stdout (for Claude, Codex and other agents).
    Mcp,
}

fn main() {
    let cli = Cli::parse();
    let result = match cli.cmd {
        Command::Mcp => mcp::serve().map(|_| Value::Null),
        Command::Tool(t) => {
            let name = t.name();
            t.run().map_err(|e| e.context(format!("{name} failed")))
        }
    };
    match result {
        Ok(Value::Null) => {}
        Ok(Value::String(s)) => println!("{s}"),
        Ok(v) => println!("{}", serde_json::to_string_pretty(&v).unwrap_or_default()),
        Err(e) => {
            eprintln!("error: {e:#}");
            std::process::exit(1);
        }
    }
}
