//! HTML/CSS layers. A headless Edge or Chrome draws the page at the canvas
//! size on a transparent background. CSS animations and the Web Animations
//! API are paused and moved to the clip time, so every frame is exact and
//! the same on every run. Pages with their own JavaScript timeline can
//! define `window.fwSeek(t)` (seconds); it is awaited before each frame.
//!
//! Frames are kept as PNG files in `<project dir>/.framewave/html/`, so a
//! page is only drawn once per frame and size. The browser starts on the
//! first page that is not cached yet and closes with the renderer.

use std::hash::{DefaultHasher, Hash, Hasher};
use std::io::{BufRead, Read, Write};
use std::net::TcpStream;
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::time::{Duration, Instant};

use anyhow::{Context, Result, anyhow, bail};
use base64::Engine;
use serde_json::{Value, json};
use tungstenite::{Message, WebSocket};

/// True for `.html` / `.htm` files.
pub fn is_html_path(p: &Path) -> bool {
    p.extension()
        .and_then(|e| e.to_str())
        .is_some_and(|e| matches!(e.to_ascii_lowercase().as_str(), "html" | "htm"))
}

/// Edge or Chrome on this PC: `FRAMEWAVE_BROWSER` first, then the usual
/// install places, then `PATH`.
pub fn find_browser() -> Option<PathBuf> {
    if let Some(p) = std::env::var_os("FRAMEWAVE_BROWSER") {
        return Some(PathBuf::from(p));
    }
    let mut spots: Vec<PathBuf> = Vec::new();
    if cfg!(windows) {
        for var in ["ProgramFiles(x86)", "ProgramFiles", "LOCALAPPDATA"] {
            if let Some(root) = std::env::var_os(var) {
                let root = PathBuf::from(root);
                spots.push(root.join("Microsoft/Edge/Application/msedge.exe"));
                spots.push(root.join("Google/Chrome/Application/chrome.exe"));
            }
        }
    } else if cfg!(target_os = "macos") {
        for app in [
            "Google Chrome.app/Contents/MacOS/Google Chrome",
            "Microsoft Edge.app/Contents/MacOS/Microsoft Edge",
            "Chromium.app/Contents/MacOS/Chromium",
        ] {
            spots.push(Path::new("/Applications").join(app));
        }
    }
    if let Some(found) = spots.into_iter().find(|p| p.is_file()) {
        return Some(found);
    }
    let names = [
        "google-chrome",
        "google-chrome-stable",
        "chromium",
        "chromium-browser",
        "microsoft-edge",
        "msedge",
        "chrome",
    ];
    let path = std::env::var_os("PATH")?;
    std::env::split_paths(&path).find_map(|dir| {
        names.iter().find_map(|n| {
            let p = dir.join(if cfg!(windows) {
                format!("{n}.exe")
            } else {
                n.to_string()
            });
            p.is_file().then_some(p)
        })
    })
}

/// Cache folder for one page at one size: changes when the file changes.
/// Changes whenever the page file is saved again.
pub fn stamp(page: &Path) -> u64 {
    let meta = std::fs::metadata(page).ok();
    let mut hs = DefaultHasher::new();
    meta.as_ref().map(|m| m.len()).hash(&mut hs);
    meta.and_then(|m| m.modified().ok()).hash(&mut hs);
    hs.finish()
}

fn cache_dir(project_dir: &Path, page: &Path, w: u32, h: u32, zoom: f64) -> PathBuf {
    let meta = std::fs::metadata(page).ok();
    let mut hs = DefaultHasher::new();
    page.to_string_lossy().hash(&mut hs);
    meta.as_ref().map(|m| m.len()).hash(&mut hs);
    meta.and_then(|m| m.modified().ok()).hash(&mut hs);
    (w, h, zoom.to_bits()).hash(&mut hs);
    project_dir
        .join(".framewave")
        .join("html")
        .join(format!("{:016x}", hs.finish()))
}

/// RGBA pixels, premultiplied, `w * h * 4` bytes.
pub struct HtmlFrame {
    pub width: u32,
    pub height: u32,
    pub rgba: Vec<u8>,
    /// The page does not move: this frame stands for every time.
    pub still: bool,
}

/// Draws HTML pages to frames. Keep one per renderer.
#[derive(Default)]
pub struct HtmlRenderer {
    browser: Option<Browser>,
    /// Why the browser could not start; kept so a render does not retry
    /// (and spawn a browser) on every frame.
    failed: Option<String>,
}

impl HtmlRenderer {
    /// Frame of `page` at clip time `t`. The page is laid out at
    /// `canvas` CSS pixels and drawn `zoom` times as big; `fps` rounds `t` to
    /// whole frames so the cache is hit while scrubbing.
    pub fn frame(
        &mut self,
        project_dir: &Path,
        page: &Path,
        canvas: (u32, u32),
        zoom: f64,
        fps: f64,
        t: f64,
    ) -> Result<HtmlFrame> {
        let zoom = zoom.clamp(0.05, 4.0);
        let dir = cache_dir(project_dir, page, canvas.0, canvas.1, zoom);
        let idx = (t.max(0.0) * fps.max(1.0)).round() as u64;
        let still = dir.join("still.png");
        if still.is_file() {
            return decode(&std::fs::read(&still)?, true);
        }
        let file = dir.join(format!("{idx:08}.png"));
        if file.is_file() {
            return decode(&std::fs::read(&file)?, false);
        }
        if let Some(e) = &self.failed {
            bail!("{e}");
        }
        if !self.browser.as_mut().is_some_and(Browser::alive) {
            self.browser = None;
            match Browser::start() {
                Ok(b) => self.browser = Some(b),
                Err(e) => {
                    let e = format!("{e:#}");
                    self.failed = Some(e.clone());
                    bail!("{e}");
                }
            }
        }
        let Some(b) = self.browser.as_mut() else {
            bail!("the browser did not start");
        };
        let animated = b.open(page, canvas, zoom)?;
        if animated {
            b.seek(idx as f64 / fps.max(1.0))?;
        }
        let png = b.screenshot()?;
        std::fs::create_dir_all(&dir)
            .with_context(|| format!("cannot write the HTML cache {}", dir.display()))?;
        let out = if animated { file } else { still };
        let tmp = out.with_extension("part");
        std::fs::write(&tmp, &png)?;
        let _ = std::fs::rename(&tmp, &out);
        decode(&png, !animated)
    }
}

fn decode(png_bytes: &[u8], still: bool) -> Result<HtmlFrame> {
    let mut dec = png::Decoder::new(std::io::Cursor::new(png_bytes));
    dec.set_transformations(png::Transformations::EXPAND | png::Transformations::STRIP_16);
    let mut reader = dec.read_info().context("bad HTML frame")?;
    let size = reader
        .output_buffer_size()
        .ok_or_else(|| anyhow!("HTML frame too big"))?;
    let mut buf = vec![0u8; size];
    let info = reader.next_frame(&mut buf)?;
    buf.truncate(info.buffer_size());
    let (w, h) = (info.width, info.height);
    let mut rgba = match info.color_type {
        png::ColorType::Rgba => buf,
        png::ColorType::Rgb => buf
            .as_chunks::<3>()
            .0
            .iter()
            .flat_map(|&[r, g, b]| [r, g, b, 255])
            .collect(),
        png::ColorType::GrayscaleAlpha => buf
            .as_chunks::<2>()
            .0
            .iter()
            .flat_map(|&[g, a]| [g, g, g, a])
            .collect(),
        _ => buf.iter().flat_map(|&g| [g, g, g, 255]).collect(),
    };
    for px in rgba.as_chunks_mut::<4>().0 {
        let a = px[3] as u32;
        if a < 255 {
            for c in &mut px[..3] {
                *c = ((*c as u32 * a + 127) / 255) as u8;
            }
        }
    }
    Ok(HtmlFrame {
        width: w,
        height: h,
        rgba,
        still,
    })
}

/// Seeks every animation on the page; `fwSeek` for pages with their own
/// timeline. Two animation frames let the page paint the new state.
const SEEK_JS: &str = r#"
window.__fwSeek = async (t) => {
  for (const a of document.getAnimations()) { a.pause(); a.currentTime = t * 1000; }
  if (typeof window.fwSeek === "function") await window.fwSeek(t);
  await new Promise((r) => { requestAnimationFrame(() => requestAnimationFrame(r)); setTimeout(r, 200); });
  return true;
};
document.getAnimations().length > 0 || typeof window.fwSeek === "function"
"#;

struct Browser {
    child: Child,
    ws: WebSocket<TcpStream>,
    id: u64,
    page: Option<(PathBuf, (u32, u32), u64, u64)>,
    animated: bool,
    profile: Option<tempfile::TempDir>,
}

impl Browser {
    fn start() -> Result<Browser> {
        let exe = find_browser().ok_or_else(|| {
            anyhow!(
                "HTML layers need Microsoft Edge or Google Chrome; install one or set FRAMEWAVE_BROWSER"
            )
        })?;
        sweep_profiles();
        let profile = tempfile::Builder::new().prefix("fw-html-").tempdir()?;
        let (mut child, port) = match launch(&exe, profile.path(), &[]) {
            // Some Linux systems block the Chrome sandbox (AppArmor on
            // Ubuntu 24.04); the pages are the user's own, so run without it.
            Err(_) if cfg!(target_os = "linux") => launch(&exe, profile.path(), &["--no-sandbox"])?,
            r => r?,
        };
        let ws = match connect(port) {
            Ok(ws) => ws,
            Err(e) => {
                let _ = child.kill();
                let _ = child.wait();
                return Err(e);
            }
        };
        let mut b = Browser {
            child,
            ws,
            id: 0,
            page: None,
            animated: false,
            profile: Some(profile),
        };
        b.call(
            "Emulation.setDefaultBackgroundColorOverride",
            json!({ "color": { "r": 0, "g": 0, "b": 0, "a": 0 } }),
        )?;
        Ok(b)
    }

    fn alive(&mut self) -> bool {
        matches!(self.child.try_wait(), Ok(None))
    }

    fn call(&mut self, method: &str, params: Value) -> Result<Value> {
        self.id += 1;
        let id = self.id;
        let msg = json!({ "id": id, "method": method, "params": params }).to_string();
        self.ws
            .send(Message::text(msg))
            .map_err(|e| anyhow!("browser: {e}"))?;
        loop {
            let m = self.ws.read().map_err(|e| anyhow!("browser: {e}"))?;
            let Message::Text(txt) = m else { continue };
            let v: Value = serde_json::from_str(txt.as_str())?;
            if v["id"].as_u64() != Some(id) {
                continue;
            }
            if let Some(err) = v.get("error") {
                bail!(
                    "browser {method}: {}",
                    err["message"].as_str().unwrap_or("error")
                );
            }
            return Ok(v["result"].clone());
        }
    }

    fn eval(&mut self, js: &str) -> Result<Value> {
        let r = self.call(
            "Runtime.evaluate",
            json!({ "expression": js, "awaitPromise": true, "returnByValue": true }),
        )?;
        if let Some(e) = r.get("exceptionDetails") {
            bail!(
                "page script error: {}",
                e["exception"]["description"]
                    .as_str()
                    .or(e["text"].as_str())
                    .unwrap_or("?")
            );
        }
        Ok(r["result"]["value"].clone())
    }

    /// Loads `page` (if it is not the open one). Returns true when it moves.
    fn open(&mut self, page: &Path, canvas: (u32, u32), zoom: f64) -> Result<bool> {
        let key = (page.to_path_buf(), canvas, zoom.to_bits(), stamp(page));
        if self.page.as_ref() == Some(&key) {
            return Ok(self.animated);
        }
        self.call(
            "Emulation.setDeviceMetricsOverride",
            json!({ "width": canvas.0, "height": canvas.1, "deviceScaleFactor": zoom, "mobile": false }),
        )?;
        let abs = std::path::absolute(page)?;
        let url = url_of(&abs);
        let r = self.call("Page.navigate", json!({ "url": url }))?;
        if let Some(e) = r["errorText"].as_str() {
            bail!("cannot open {}: {e}", page.display());
        }
        let until = Instant::now() + Duration::from_secs(20);
        while self.eval("document.readyState")? != "complete" {
            if Instant::now() > until {
                bail!("{} did not finish loading in 20 s", page.display());
            }
            std::thread::sleep(Duration::from_millis(20));
        }
        self.eval("document.fonts.ready.then(() => true)")?;
        self.animated = self.eval(SEEK_JS)?.as_bool().unwrap_or(false);
        self.page = Some(key);
        Ok(self.animated)
    }

    fn seek(&mut self, t: f64) -> Result<()> {
        self.eval(&format!("window.__fwSeek({t})"))?;
        Ok(())
    }

    fn screenshot(&mut self) -> Result<Vec<u8>> {
        let r = self.call(
            "Page.captureScreenshot",
            json!({ "format": "png", "fromSurface": true }),
        )?;
        let data = r["data"]
            .as_str()
            .ok_or_else(|| anyhow!("the browser sent no picture"))?;
        Ok(base64::engine::general_purpose::STANDARD.decode(data)?)
    }
}

impl Drop for Browser {
    fn drop(&mut self) {
        // Closing through DevTools ends every browser process, so the
        // profile folder can be removed; kill is the fallback.
        let id = self.id + 1;
        let _ = self.ws.send(Message::text(
            json!({ "id": id, "method": "Browser.close" }).to_string(),
        ));
        let until = Instant::now() + Duration::from_secs(3);
        while Instant::now() < until && matches!(self.child.try_wait(), Ok(None)) {
            std::thread::sleep(Duration::from_millis(20));
        }
        let _ = self.child.kill();
        let _ = self.child.wait();
        // Helper processes let go of the profile a moment later.
        if let Some(dir) = self.profile.take() {
            let path = dir.keep();
            for _ in 0..30 {
                if std::fs::remove_dir_all(&path).is_ok() || !path.exists() {
                    break;
                }
                std::thread::sleep(Duration::from_millis(100));
            }
        }
    }
}

/// Removes browser profiles left behind when Framewave was killed (an MCP
/// client stopping the server, a crash). A profile counts as left behind
/// when it is older than ten minutes and no browser answers on its port.
fn sweep_profiles() {
    let Ok(dir) = std::fs::read_dir(std::env::temp_dir()) else {
        return;
    };
    for e in dir.flatten() {
        let path = e.path();
        let fresh = e
            .metadata()
            .and_then(|m| m.modified())
            .ok()
            .and_then(|t| t.elapsed().ok())
            .is_none_or(|age| age < Duration::from_secs(600));
        if fresh || !e.file_name().to_string_lossy().starts_with("fw-html-") {
            continue;
        }
        let port = std::fs::read_to_string(path.join("DevToolsActivePort"))
            .ok()
            .and_then(|s| s.lines().next().and_then(|l| l.trim().parse::<u16>().ok()));
        let alive = port.is_some_and(|p| {
            TcpStream::connect_timeout(&([127, 0, 0, 1], p).into(), Duration::from_millis(200))
                .is_ok()
        });
        if !alive {
            let _ = std::fs::remove_dir_all(&path);
        }
    }
}

/// Starts the browser headless and waits for its DevTools port.
fn launch(exe: &Path, profile: &Path, extra: &[&str]) -> Result<(Child, u16)> {
    let mut child = Command::new(exe)
        .args([
            "--headless=new",
            "--remote-debugging-port=0",
            "--no-first-run",
            "--no-default-browser-check",
            "--hide-scrollbars",
            "--mute-audio",
            "--disable-extensions",
            "--disable-background-networking",
            "--disable-sync",
            "--allow-file-access-from-files",
        ])
        .args(extra)
        .arg(format!("--user-data-dir={}", profile.display()))
        .arg("about:blank")
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()
        .with_context(|| format!("cannot start {}", exe.display()))?;
    let port_file = profile.join("DevToolsActivePort");
    let until = Instant::now() + Duration::from_secs(20);
    loop {
        if let Ok(s) = std::fs::read_to_string(&port_file)
            && let Some(p) = s.lines().next().and_then(|l| l.trim().parse().ok())
        {
            return Ok((child, p));
        }
        if Instant::now() > until || child.try_wait()?.is_some() {
            let _ = child.kill();
            bail!("{} did not start in headless mode", exe.display());
        }
        std::thread::sleep(Duration::from_millis(50));
    }
}

/// WebSocket to the browser's first page.
fn connect(port: u16) -> Result<WebSocket<TcpStream>> {
    let list: Value = serde_json::from_str(&http_get(port, "/json/list")?)?;
    let url = list
        .as_array()
        .and_then(|l| l.iter().find(|t| t["type"] == "page"))
        .and_then(|t| t["webSocketDebuggerUrl"].as_str())
        .ok_or_else(|| anyhow!("the browser has no page to draw on"))?
        .to_string();
    let stream = TcpStream::connect(("127.0.0.1", port))?;
    stream.set_read_timeout(Some(Duration::from_secs(60)))?;
    let (ws, _) = tungstenite::client(url.as_str(), stream)
        .map_err(|e| anyhow!("cannot talk to the browser: {e}"))?;
    Ok(ws)
}

/// `file:///C:/a%20b/page.html`
fn url_of(abs: &Path) -> String {
    let s = abs.to_string_lossy().replace('\\', "/");
    let s = s.strip_prefix("//?/").unwrap_or(&s);
    let mut out = String::from(if s.starts_with('/') {
        "file://"
    } else {
        "file:///"
    });
    for b in s.bytes() {
        match b {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'/' | b':' | b'-' | b'_' | b'.' | b'~' => {
                out.push(b as char)
            }
            _ => out.push_str(&format!("%{b:02X}")),
        }
    }
    out
}

fn http_get(port: u16, path: &str) -> Result<String> {
    let mut s = TcpStream::connect(("127.0.0.1", port))?;
    s.set_read_timeout(Some(Duration::from_secs(10)))?;
    write!(
        s,
        "GET {path} HTTP/1.1\r\nHost: 127.0.0.1:{port}\r\nConnection: close\r\n\r\n"
    )?;
    // The DevTools server keeps the connection open, so read by length.
    let mut r = std::io::BufReader::new(s);
    let mut len = None;
    loop {
        let mut line = String::new();
        if r.read_line(&mut line)? == 0 {
            bail!("bad answer from the browser");
        }
        let line = line.trim_end();
        if line.is_empty() {
            break;
        }
        if let Some((k, v)) = line.split_once(':')
            && k.eq_ignore_ascii_case("content-length")
        {
            len = v.trim().parse::<usize>().ok();
        }
    }
    let mut body = Vec::new();
    match len {
        Some(n) => {
            body.resize(n, 0);
            r.read_exact(&mut body)?;
        }
        None => {
            r.read_to_end(&mut body)?;
        }
    }
    Ok(String::from_utf8_lossy(&body).into_owned())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn file_urls_are_escaped() {
        assert_eq!(
            url_of(Path::new("C:\\My Clips\\a#1.html")),
            "file:///C:/My%20Clips/a%231.html"
        );
        assert_eq!(url_of(Path::new("/home/u/x.html")), "file:///home/u/x.html");
    }

    #[test]
    fn html_files_are_known() {
        assert!(is_html_path(Path::new("card.HTML")));
        assert!(!is_html_path(Path::new("card.png")));
    }
}

#[cfg(test)]
mod browser_tests {
    use super::*;

    /// Draws a real page when Edge or Chrome is installed (skips otherwise).
    #[test]
    fn draws_a_page_with_a_browser() {
        if find_browser().is_none() {
            eprintln!("no browser, skipped");
            return;
        }
        let dir = tempfile::tempdir().unwrap();
        let page = dir.path().join("card.html");
        std::fs::write(
            &page,
            "<body style='margin:0;background:transparent'><div style='width:50%;height:100%;background:#ff0000'></div></body>",
        )
        .unwrap();
        let mut r = HtmlRenderer::default();
        let f = r
            .frame(dir.path(), &page, (64, 32), 1.0, 30.0, 0.0)
            .unwrap();
        assert_eq!((f.width, f.height), (64, 32));
        let px = |x: usize, y: usize| &f.rgba[(y * 64 + x) * 4..][..4];
        assert_eq!(px(5, 5), [255, 0, 0, 255], "left half is red");
        assert_eq!(px(60, 5)[3], 0, "right half is see-through");
        assert!(f.still);
        // Second time comes from the cache, no browser needed.
        let again = HtmlRenderer::default()
            .frame(dir.path(), &page, (64, 32), 1.0, 30.0, 2.0)
            .unwrap();
        assert_eq!(again.rgba, f.rgba);
    }
}
