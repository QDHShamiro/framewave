//! Framewave desktop app: live preview, timeline and the same edit tools the
//! CLI and AI agents use. Every edit goes through `framewave::tools::call`,
//! so undo, validation and the project file work exactly like for an agent,
//! and edits an agent makes while the app is open show up right away.

#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod audio;
mod engine;
mod thumbs;
mod waves;

use std::path::{Path, PathBuf};
use std::sync::Mutex;

use fw_core::Project;
use notify::{RecursiveMode, Watcher};
use serde_json::{Value, json};
use tauri::http::{Response, StatusCode};
use tauri::{AppHandle, Emitter, Manager, State};

struct App {
    path: Mutex<Option<PathBuf>>,
    engine: engine::Engine,
    player: audio::Player,
    thumbs: thumbs::Thumbs,
    waves: waves::Waves,
    watcher: Mutex<Option<notify::RecommendedWatcher>>,
}

type Res<T> = Result<T, String>;

fn err(e: impl std::fmt::Display) -> String {
    format!("{e:#}")
}

impl App {
    fn path(&self) -> Res<PathBuf> {
        self.path
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .clone()
            .ok_or_else(|| "no project open".to_string())
    }
}

/// Project file and contents for the UI.
fn view(path: &Path) -> Res<Value> {
    let p = Project::load(path).map_err(err)?;
    let issues = fw_core::validate(&p);
    Ok(json!({
        "path": path,
        "name": path.file_name().map(|n| n.to_string_lossy()),
        "duration": p.duration(),
        "issues": issues,
        "project": p,
    }))
}

/// Opens a project; a media file gets a new project next to it.
#[tauri::command(async)]
async fn open(app: AppHandle, state: State<'_, App>, path: Option<String>) -> Res<Value> {
    let picked = match path {
        Some(p) => PathBuf::from(p),
        None => match rfd::AsyncFileDialog::new()
            .set_title("Open a project or a video")
            .add_filter(
                "Projects and media",
                &[
                    "json", "mp4", "mov", "mkv", "webm", "avi", "m4v", "mp3", "wav", "m4a", "png",
                    "jpg", "jpeg",
                ],
            )
            .pick_file()
            .await
        {
            Some(f) => f.path().to_path_buf(),
            None => return Ok(Value::Null),
        },
    };
    let project = tauri::async_runtime::spawn_blocking(move || project_for(&picked))
        .await
        .map_err(err)??;
    let project = std::path::absolute(&project).map_err(err)?;
    *state.path.lock().unwrap_or_else(|e| e.into_inner()) = Some(project.clone());
    state.engine.open(project.clone());
    state.player.seek(0.0);
    watch(&app, &state, &project);
    view(&project)
}

fn project_for(picked: &Path) -> Res<PathBuf> {
    let name = picked.to_string_lossy();
    if name.ends_with(".fw.json") || name.ends_with(".json") {
        return Ok(picked.to_path_buf());
    }
    let stem = picked
        .file_stem()
        .map(|s| s.to_string_lossy())
        .unwrap_or_default();
    let project = picked.with_file_name(format!("{stem}.fw.json"));
    if !project.exists() {
        framewave::tools::call("new", json!({ "project": project, "media": [picked] }))
            .map_err(err)?;
    }
    Ok(project)
}

/// Tells the UI when the project file changes, e.g. after an AI agent edit.
fn watch(app: &AppHandle, state: &State<'_, App>, project: &Path) {
    let target = project.to_path_buf();
    let handle = app.clone();
    let watcher = notify::recommended_watcher(move |res: notify::Result<notify::Event>| {
        if let Ok(ev) = res
            && ev.kind.is_modify() | ev.kind.is_create()
            && ev.paths.iter().any(|p| p == &target)
        {
            let _ = handle.emit("project-changed", ());
        }
    });
    let mut slot = state.watcher.lock().unwrap_or_else(|e| e.into_inner());
    *slot = None;
    if let Ok(mut w) = watcher
        && let Some(dir) = project.parent()
        && w.watch(dir, RecursiveMode::NonRecursive).is_ok()
    {
        *slot = Some(w);
    }
}

#[tauri::command]
fn project(state: State<'_, App>) -> Res<Value> {
    view(&state.path()?)
}

/// Runs any Framewave tool (`split`, `move`, `trim`, `undo`, `silence`, ...)
/// on the open project; `project` is filled in.
#[tauri::command(async)]
async fn tool(state: State<'_, App>, name: String, mut args: Value) -> Res<Value> {
    let path = state.path()?;
    if !args.is_object() {
        args = json!({});
    }
    if args.get("project").is_none() {
        args["project"] = json!(path);
    }
    // One edit at a time: two quick clicks must not both load the old file
    // and let the second save drop the first change.
    static EDITS: Mutex<()> = Mutex::new(());
    tauri::async_runtime::spawn_blocking(move || {
        let _one = EDITS.lock().unwrap_or_else(|e| e.into_inner());
        framewave::tools::call(&name, args)
    })
    .await
    .map_err(err)?
    .map_err(err)
}

#[tauri::command]
fn play(state: State<'_, App>, at: f64) -> Res<()> {
    let path = state.path()?;
    let project = Project::load(&path).map_err(err)?;
    let at = if at >= project.duration() - 0.01 {
        0.0
    } else {
        at
    };
    state
        .player
        .play(project, framewave::store::base_of(&path), at);
    Ok(())
}

#[tauri::command]
fn pause(state: State<'_, App>) -> f64 {
    state.player.pause()
}

#[tauri::command]
fn seek(state: State<'_, App>, at: f64) {
    state.player.seek(at);
}

#[tauri::command]
fn position(state: State<'_, App>) -> Value {
    let (t, playing) = state.player.position();
    json!({ "t": t, "playing": playing })
}

/// Asks for media files to add to the timeline.
#[tauri::command(async)]
async fn pick_media() -> Vec<String> {
    rfd::AsyncFileDialog::new()
        .set_title("Add media")
        .add_filter(
            "Media",
            &[
                "mp4", "mov", "mkv", "webm", "avi", "m4v", "mp3", "wav", "m4a", "flac", "ogg",
                "png", "jpg", "jpeg", "webp", "html", "htm",
            ],
        )
        .pick_files()
        .await
        .unwrap_or_default()
        .iter()
        .map(|f| f.path().to_string_lossy().into_owned())
        .collect()
}

/// Asks where to save an export.
#[tauri::command(async)]
async fn save_dialog(name: String) -> Option<String> {
    rfd::AsyncFileDialog::new()
        .set_title("Export video")
        .set_file_name(name)
        .add_filter("Video", &["mp4", "mov", "webm", "mkv"])
        .save_file()
        .await
        .map(|f| f.path().to_string_lossy().into_owned())
}

/// Value of `name` in the request's query string, percent-decoded.
fn query(req: &tauri::http::Request<Vec<u8>>, name: &str) -> Option<String> {
    let q = req.uri().query()?;
    q.split('&').find_map(|kv| {
        let (k, v) = kv.split_once('=')?;
        (k == name).then(|| percent_decode(v))
    })
}

fn percent_decode(s: &str) -> String {
    let b = s.as_bytes();
    let mut out = Vec::with_capacity(b.len());
    let mut i = 0;
    while i < b.len() {
        let hex = |c: u8| (c as char).to_digit(16);
        match b[i] {
            b'%' if i + 2 < b.len() => {
                if let (Some(h), Some(l)) = (hex(b[i + 1]), hex(b[i + 2])) {
                    out.push((h * 16 + l) as u8);
                    i += 3;
                    continue;
                }
                out.push(b'%');
            }
            b'+' => out.push(b' '),
            c => out.push(c),
        }
        i += 1;
    }
    String::from_utf8_lossy(&out).into_owned()
}

fn respond(
    responder: tauri::UriSchemeResponder,
    status: StatusCode,
    kind: &str,
    body: Vec<u8>,
    cache: &str,
) {
    let resp = Response::builder()
        .status(status)
        .header("Content-Type", kind)
        .header("Cache-Control", cache)
        .header("Access-Control-Allow-Origin", "*")
        .body(body)
        .expect("valid response");
    responder.respond(resp);
}

/// `fwframe://localhost/frame?t=1.5` → JPEG of the timeline at 1.5 s.
fn frame_protocol(
    app: &AppHandle,
    req: tauri::http::Request<Vec<u8>>,
    responder: tauri::UriSchemeResponder,
) {
    let t = query(&req, "t")
        .and_then(|v| v.parse::<f64>().ok())
        .unwrap_or(0.0);
    app.state::<App>().engine.frame(
        t,
        Box::new(move |res| {
            let (status, kind, body) = match res {
                None => (StatusCode::NO_CONTENT, "text/plain", Vec::new()),
                Some(Ok(jpg)) => (StatusCode::OK, "image/jpeg", jpg),
                Some(Err(e)) => (
                    StatusCode::INTERNAL_SERVER_ERROR,
                    "text/plain",
                    err(e).into_bytes(),
                ),
            };
            respond(responder, status, kind, body, "no-store");
        }),
    );
}

/// `fwwave://localhost/wave?src=music.mp3` → the loudness peaks of a source
/// file, one byte per 1/100 s.
fn wave_protocol(
    app: &AppHandle,
    req: tauri::http::Request<Vec<u8>>,
    responder: tauri::UriSchemeResponder,
) {
    let state = app.state::<App>();
    let (Some(src), Ok(project)) = (query(&req, "src"), state.path()) else {
        return respond(
            responder,
            StatusCode::BAD_REQUEST,
            "text/plain",
            b"src missing".to_vec(),
            "no-store",
        );
    };
    let path = fw_media::audio::resolve(&framewave::store::base_of(&project), &src);
    state.waves.get(
        path,
        Box::new(move |res| match res {
            Ok(peaks) => respond(
                responder,
                StatusCode::OK,
                "application/octet-stream",
                peaks.to_vec(),
                "max-age=3600",
            ),
            Err(e) => respond(
                responder,
                StatusCode::NOT_FOUND,
                "text/plain",
                err(e).into_bytes(),
                "no-store",
            ),
        }),
    );
}

/// `fwthumb://localhost/thumb?src=b1.mp4&t=2&h=46` → small JPEG of a source
/// file (relative paths are relative to the open project).
fn thumb_protocol(
    app: &AppHandle,
    req: tauri::http::Request<Vec<u8>>,
    responder: tauri::UriSchemeResponder,
) {
    let state = app.state::<App>();
    let (Some(src), Ok(project)) = (query(&req, "src"), state.path()) else {
        return respond(
            responder,
            StatusCode::BAD_REQUEST,
            "text/plain",
            b"src missing".to_vec(),
            "no-store",
        );
    };
    let t = query(&req, "t")
        .and_then(|v| v.parse::<f64>().ok())
        .unwrap_or(0.0);
    let h = query(&req, "h")
        .and_then(|v| v.parse::<u32>().ok())
        .unwrap_or(48)
        .clamp(16, 360);
    let path = fw_media::audio::resolve(&framewave::store::base_of(&project), &src);
    state.thumbs.get(
        path,
        t,
        h,
        Box::new(move |res| match res {
            Ok(jpg) => respond(
                responder,
                StatusCode::OK,
                "image/jpeg",
                jpg.to_vec(),
                "max-age=3600",
            ),
            Err(e) => respond(
                responder,
                StatusCode::NOT_FOUND,
                "text/plain",
                err(e).into_bytes(),
                "no-store",
            ),
        }),
    );
}

fn main() {
    let start = std::env::args().nth(1).map(PathBuf::from);
    tauri::Builder::default()
        .manage(App {
            path: Mutex::new(None),
            engine: engine::Engine::start(),
            player: audio::Player::start(),
            thumbs: thumbs::Thumbs::start(),
            waves: waves::Waves::default(),
            watcher: Mutex::new(None),
        })
        .register_asynchronous_uri_scheme_protocol("fwframe", |ctx, req, responder| {
            frame_protocol(ctx.app_handle(), req, responder)
        })
        .register_asynchronous_uri_scheme_protocol("fwthumb", |ctx, req, responder| {
            thumb_protocol(ctx.app_handle(), req, responder)
        })
        .register_asynchronous_uri_scheme_protocol("fwwave", |ctx, req, responder| {
            wave_protocol(ctx.app_handle(), req, responder)
        })
        .invoke_handler(tauri::generate_handler![
            open,
            project,
            tool,
            play,
            pause,
            seek,
            position,
            save_dialog,
            pick_media,
            start_path,
            ffmpeg_ok
        ])
        .setup(move |app| {
            app.manage(StartPath(start.map(|p| p.to_string_lossy().into_owned())));
            Ok(())
        })
        .run(tauri::generate_context!())
        .expect("run Framewave");
}

struct StartPath(Option<String>);

/// File given on the command line (`framewave-app edit.fw.json`).
#[cfg(test)]
mod tests {
    #[test]
    fn percent_decoding() {
        assert_eq!(super::percent_decode("C%3A%2Fa%20b%2B.mp4"), "C:/a b+.mp4");
        assert_eq!(super::percent_decode("100%"), "100%");
        assert_eq!(super::percent_decode("%E2%9C%93"), "✓");
    }
}

/// Whether ffmpeg runs; the app can't read or export anything without it.
#[tauri::command]
async fn ffmpeg_ok() -> bool {
    tauri::async_runtime::spawn_blocking(|| {
        fw_media::proc::ffmpeg()
            .arg("-version")
            .output()
            .map(|o| o.status.success())
            .unwrap_or(false)
    })
    .await
    .unwrap_or(false)
}

#[tauri::command]
fn start_path(state: State<'_, StartPath>) -> Option<String> {
    state.0.clone()
}
