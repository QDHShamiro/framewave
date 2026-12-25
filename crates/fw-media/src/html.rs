//! HTML/CSS layers. A headless Edge or Chrome draws the page at the canvas
//! size on a transparent background. CSS animations and the Web Animations
//! API are paused and moved to the clip time, so every frame is exact and
//! the same on every run. Pages with their own JavaScript timeline can
//! define `window.fwSeek(t)` (seconds); it is awaited before each frame.
//! It must draw from `t` alone: several tabs draw different frames at the
//! same time. `Math.random` is seeded, so every tab and run sees one layout.
//!
//! The browser paints in software, so every run gets the same pixels. WebGL
//! stays on the graphics card, where there is one.
//!
//! A browser keeps a layer as it first drew it (`will-change`), so a frame
//! also depends on the frames before it. Every tab therefore passes through
//! all frames of a playing page, and looks like one tab that drew them all.
//!
//! No wait is without a limit. A browser that stops answering is started
//! again; after a few tries the frame fails with [`BrowserLost`].
//!
//! Frames are kept as PNG files in `<project dir>/.framewave/html/`, so a
//! page is only drawn once per frame and size. The browser starts on the
//! first page that is not cached yet and closes with the renderer.

use std::collections::{HashMap, HashSet};
use std::hash::{DefaultHasher, Hash, Hasher};
use std::io::{self, BufRead, Read, Write};
use std::net::TcpStream;
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::sync::{Arc, Mutex, PoisonError, mpsc};
use std::thread::JoinHandle;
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

/// Tries per frame before it is given up.
const TRIES: u32 = 3;

/// Longest waits for the browser.
#[derive(Clone, Copy)]
struct Limits {
    /// One DevTools answer.
    call: Duration,
    /// One frame.
    frame: Duration,
}

impl Default for Limits {
    fn default() -> Self {
        Limits {
            call: Duration::from_secs(60),
            frame: Duration::from_secs(90),
        }
    }
}

/// The browser stopped answering. Unlike a broken page this should end a
/// render: a video without the layer would look finished.
#[derive(Debug)]
pub struct BrowserLost(String);

impl std::fmt::Display for BrowserLost {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "browser: {}", self.0)
    }
}

impl std::error::Error for BrowserLost {}

/// Draws HTML pages to frames. Keep one per renderer.
#[derive(Default)]
pub struct HtmlRenderer {
    browser: Option<Browser>,
    /// Why the browser could not start; kept so a render does not retry
    /// (and spawn a browser) on every frame.
    failed: Option<String>,
    /// A browser has started once, so a failing start now means it was lost.
    started: bool,
    /// Last frame asked of each page and where it started to play forward.
    last: HashMap<PathBuf, (u64, u64)>,
    /// Failed tries of frames that are not drawn yet.
    tries: HashMap<PathBuf, u32>,
    limits: Limits,
    /// DevTools port of a stand-in browser.
    #[cfg(test)]
    stand_in: Option<u16>,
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
        let (playing, from) = match self.last.get(&dir) {
            Some(&(last, from)) if last + 1 == idx => (true, from),
            Some(&(last, from)) if last == idx => (false, from),
            _ => (false, idx),
        };
        self.last.insert(dir.clone(), (idx, from));
        let still = dir.join("still.png");
        if still.is_file() {
            return decode(&std::fs::read(&still)?, true);
        }
        let job = |i: u64| Job {
            page: page.to_path_buf(),
            canvas,
            zoom,
            from,
            idx: i,
            fps: fps.max(1.0),
            file: dir.join(format!("{i:08}.png")),
        };
        // Draw the next frames while this one is put into the video.
        let ahead: Vec<Job> = (1..=if playing { TABS } else { 0 })
            .map(|n| job(idx + n))
            .collect();
        let wanted = job(idx);
        if wanted.file.is_file() {
            if let Some(b) = self.running() {
                for next in ahead {
                    b.request(next)?;
                }
            }
            return decode(&std::fs::read(&wanted.file)?, false);
        }
        let out = self
            .draw(&wanted, &ahead)
            .map_err(|e| e.context(format!("cannot draw frame {idx} of {}", page.display())))?;
        decode(&std::fs::read(&out)?, out == still)
    }

    /// Draws `job`, and `ahead` behind it. A browser that stops answering is
    /// started again, up to [`TRIES`] tries in all.
    fn draw(&mut self, job: &Job, ahead: &[Job]) -> Result<PathBuf> {
        loop {
            let e = match self.try_draw(job, ahead) {
                Ok(out) => {
                    self.tries.remove(&job.file);
                    return Ok(out);
                }
                // A broken page fails the same way every time.
                Err(e) if !e.is::<BrowserLost>() => return Err(e),
                Err(e) => e,
            };
            self.browser = None;
            let tries = self.tries.entry(job.file.clone()).or_default();
            *tries += 1;
            if *tries >= TRIES {
                self.tries.remove(&job.file);
                return Err(e.context(format!("given up after {TRIES} tries")));
            }
        }
    }

    fn try_draw(&mut self, job: &Job, ahead: &[Job]) -> Result<PathBuf> {
        if self.running().is_none() {
            self.start()?;
        }
        let Some(b) = self.browser.as_mut() else {
            bail!("the browser did not start");
        };
        b.request(job.clone())?;
        for next in ahead {
            b.request(next.clone())?;
        }
        b.wait(&job.file, &mut self.tries)
    }

    /// The browser, unless it has ended or one of its tabs stopped answering.
    fn running(&mut self) -> Option<&mut Browser> {
        if let Some(b) = self.browser.as_mut() {
            b.collect(&mut self.tries);
            if b.lost || !b.alive() {
                self.browser = None;
            }
        }
        self.browser.as_mut()
    }

    fn start(&mut self) -> Result<()> {
        if let Some(e) = &self.failed {
            bail!("{e}");
        }
        #[cfg(test)]
        let new = match self.stand_in {
            Some(port) => Browser::attach(port, None, None, self.limits),
            None => Browser::start(self.limits),
        };
        #[cfg(not(test))]
        let new = Browser::start(self.limits);
        match new {
            Ok(b) => {
                self.browser = Some(b);
                self.started = true;
                Ok(())
            }
            Err(e) if e.is::<BrowserLost>() => Err(e),
            Err(e) if self.started => Err(BrowserLost(format!("{e:#}")).into()),
            Err(e) => {
                let e = format!("{e:#}");
                self.failed = Some(e.clone());
                bail!("{e}");
            }
        }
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

/// Most frames a tab passes through before the one it draws.
const MAX_PASSED: u64 = 600;

/// Tabs that draw at the same time, and how many frames a playing page is
/// drawn ahead.
const TABS: u64 = 3;

/// Browser flags: paint in software, animate where the seek happens, and
/// never slow down a page because its window counts as hidden or covered.
const DRAW_FLAGS: [&str; 9] = [
    // Not `--disable-gpu`: that would move WebGL to the processor too.
    "--disable-gpu-compositing",
    "--disable-gpu-rasterization",
    "--disable-accelerated-2d-canvas",
    // Without a graphics card WebGL runs in software instead of failing.
    "--enable-unsafe-swiftshader",
    // Else a CSS animation runs on a frame past the seek before it stops.
    "--disable-threaded-animation",
    "--disable-renderer-backgrounding",
    "--disable-background-timer-throttling",
    "--disable-backgrounding-occluded-windows",
    "--disable-features=CalculateNativeWinOcclusion",
];

/// Runs before the page's own scripts. Without a fixed seed every tab would
/// lay out random things (confetti, particles) in its own way.
const RANDOM_JS: &str = r#"{
  let s = 1;
  Math.random = () => {
    s = (s + 0x6d2b79f5) | 0;
    let x = Math.imul(s ^ (s >>> 15), 1 | s);
    x ^= x + Math.imul(x ^ (x >>> 7), 61 | x);
    return ((x ^ (x >>> 14)) >>> 0) / 4294967296;
  };
  // A dialog would wait for an answer that never comes.
  window.alert = window.confirm = window.prompt = () => {};
}"#;

/// Seeks every animation on the page; `fwSeek` for pages with their own
/// timeline. Two animation frames let the page paint the new state.
const SEEK_JS: &str = r#"
window.__fwSeek = async (t, passed) => {
  const set = async (t) => {
    for (const a of document.getAnimations()) { a.pause(); a.currentTime = t * 1000; }
    if (typeof window.fwSeek === "function") await window.fwSeek(t);
  };
  // Frames other tabs draw are only painted here, not captured.
  for (const p of passed) {
    await set(p);
    await new Promise((r) => { requestAnimationFrame(() => setTimeout(r)); setTimeout(r, 200); });
  }
  await set(t);
  await new Promise((r) => { requestAnimationFrame(() => requestAnimationFrame(r)); setTimeout(r, 200); });
  return true;
};
document.getAnimations().length > 0 || typeof window.fwSeek === "function"
"#;

/// One frame to draw into the cache.
#[derive(Clone)]
struct Job {
    page: PathBuf,
    canvas: (u32, u32),
    zoom: f64,
    /// The page plays from frame `from`; this is frame `idx`.
    from: u64,
    idx: u64,
    fps: f64,
    file: PathBuf,
}

/// The job's `file` and where its picture was written.
type Done = (PathBuf, Result<PathBuf>);

/// The browser process and the threads that drive its tabs.
struct Browser {
    /// None for the stand-in of the tests.
    child: Option<Child>,
    control: Tab,
    jobs: Option<mpsc::Sender<Job>>,
    done: mpsc::Receiver<Done>,
    workers: Vec<JoinHandle<()>>,
    busy: HashSet<PathBuf>,
    /// A tab stopped answering.
    lost: bool,
    frame_limit: Duration,
    profile: Option<tempfile::TempDir>,
}

impl Browser {
    fn start(limits: Limits) -> Result<Browser> {
        let exe = find_browser().ok_or_else(|| {
            anyhow!(
                "HTML layers need Microsoft Edge or Google Chrome; install one or set FRAMEWAVE_BROWSER"
            )
        })?;
        sweep_profiles();
        let profile = tempfile::Builder::new().prefix("fw-html-").tempdir()?;
        let (child, port) = match launch(&exe, profile.path(), &DRAW_FLAGS) {
            // Some Linux systems block the Chrome sandbox (AppArmor on
            // Ubuntu 24.04); the pages are the user's own, so run without it.
            Err(_) if cfg!(target_os = "linux") => {
                let mut flags = DRAW_FLAGS.to_vec();
                flags.push("--no-sandbox");
                launch(&exe, profile.path(), &flags)?
            }
            r => r?,
        };
        // It runs, so a setup that fails means it was lost (a loaded PC).
        Browser::attach(port, Some(child), Some(profile), limits).map_err(|e| {
            if e.is::<BrowserLost>() {
                e
            } else {
                BrowserLost(format!("{e:#}")).into()
            }
        })
    }

    /// Opens the tabs of the browser listening on `port`.
    fn attach(
        port: u16,
        mut child: Option<Child>,
        profile: Option<tempfile::TempDir>,
        limits: Limits,
    ) -> Result<Browser> {
        let control = match connect(port, limits.call) {
            Ok(tab) => tab,
            Err(e) => {
                if let Some(c) = child.as_mut() {
                    let _ = c.kill();
                    let _ = c.wait();
                }
                return Err(e);
            }
        };
        let (jobs, queue) = mpsc::channel::<Job>();
        let (report, done) = mpsc::channel();
        let mut b = Browser {
            child,
            control,
            jobs: Some(jobs),
            done,
            workers: Vec::new(),
            busy: HashSet::new(),
            lost: false,
            frame_limit: limits.frame,
            profile,
        };
        let queue = Arc::new(Mutex::new(queue));
        for _ in 0..TABS {
            // A window each: a tab behind another one draws no pictures.
            let target = b.control.call(
                "Target.createTarget",
                json!({ "url": "about:blank", "newWindow": true }),
            )?;
            let id = target["targetId"]
                .as_str()
                .ok_or_else(|| anyhow!("the browser opened no tab"))?;
            let url = format!("ws://127.0.0.1:{port}/devtools/page/{id}");
            let mut tab = open_socket(port, &url, limits.call)?;
            tab.call(
                "Emulation.setDefaultBackgroundColorOverride",
                json!({ "color": { "r": 0, "g": 0, "b": 0, "a": 0 } }),
            )?;
            // Without this the script below is silently not run.
            tab.call("Page.enable", json!({}))?;
            tab.call(
                "Page.addScriptToEvaluateOnNewDocument",
                json!({ "source": RANDOM_JS }),
            )?;
            let (queue, report) = (queue.clone(), report.clone());
            b.workers.push(std::thread::spawn(move || {
                loop {
                    let next = queue.lock().unwrap_or_else(PoisonError::into_inner).recv();
                    let Ok(job) = next else { break };
                    let out = tab.draw(&job);
                    if report.send((job.file, out)).is_err() {
                        break;
                    }
                }
            }));
        }
        Ok(b)
    }

    fn alive(&mut self) -> bool {
        self.child
            .as_mut()
            .is_none_or(|c| matches!(c.try_wait(), Ok(None)))
    }

    /// Takes over the jobs that have finished.
    fn collect(&mut self, tries: &mut HashMap<PathBuf, u32>) {
        while let Ok((file, out)) = self.done.try_recv() {
            self.busy.remove(&file);
            self.note(file, out, tries);
        }
    }

    /// Counts a try for a frame nobody waits for yet. Other errors come up
    /// again when the frame is asked for.
    fn note(&mut self, file: PathBuf, out: Result<PathBuf>, tries: &mut HashMap<PathBuf, u32>) {
        if out.is_err_and(|e| e.is::<BrowserLost>()) {
            self.lost = true;
            *tries.entry(file).or_default() += 1;
        }
    }

    /// Queues a frame unless it is cached or being drawn.
    fn request(&mut self, job: Job) -> Result<()> {
        if self.busy.contains(&job.file) || job.file.is_file() {
            return Ok(());
        }
        self.busy.insert(job.file.clone());
        self.jobs
            .as_ref()
            .and_then(|jobs| jobs.send(job).ok())
            .ok_or_else(|| BrowserLost("drawing has stopped".into()).into())
    }

    /// Waits until a requested frame is drawn, at most the frame limit.
    fn wait(&mut self, wanted: &Path, tries: &mut HashMap<PathBuf, u32>) -> Result<PathBuf> {
        let until = Instant::now() + self.frame_limit;
        while self.busy.contains(wanted) {
            let left = until.saturating_duration_since(Instant::now());
            let (file, out) = self
                .done
                .recv_timeout(left)
                .map_err(|_| BrowserLost(format!("no picture within {:?}", self.frame_limit)))?;
            self.busy.remove(&file);
            if file == wanted {
                return out;
            }
            self.note(file, out, tries);
        }
        // Finished before we looked, so it was never queued again.
        Ok(wanted.to_path_buf())
    }
}

/// A socket that gives up at `until`, however much the other side sends: a
/// plain read timeout starts over with every event of the browser.
struct Timed {
    stream: TcpStream,
    until: Instant,
}

impl Timed {
    fn new(port: u16, limit: Duration) -> io::Result<Timed> {
        let addr = ([127, 0, 0, 1], port).into();
        Ok(Timed {
            stream: TcpStream::connect_timeout(&addr, limit)?,
            until: Instant::now() + limit,
        })
    }

    fn left(&self) -> io::Result<Option<Duration>> {
        let left = self.until.saturating_duration_since(Instant::now());
        if left.is_zero() {
            return Err(io::ErrorKind::TimedOut.into());
        }
        Ok(Some(left))
    }
}

impl Read for Timed {
    fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
        self.stream.set_read_timeout(self.left()?)?;
        self.stream.read(buf)
    }
}

impl Write for Timed {
    fn write(&mut self, buf: &[u8]) -> io::Result<usize> {
        self.stream.set_write_timeout(self.left()?)?;
        self.stream.write(buf)
    }

    fn flush(&mut self) -> io::Result<()> {
        self.stream.flush()
    }
}

/// DevTools connection to one tab.
struct Tab {
    ws: WebSocket<Timed>,
    /// Longest wait for one answer.
    limit: Duration,
    id: u64,
    page: Option<(PathBuf, (u32, u32), u64, u64)>,
    animated: bool,
    /// Frame the open page was last moved to.
    seeked: Option<u64>,
}

impl Tab {
    /// Draws one frame and writes it to the cache; a page that does not
    /// move goes to `still.png` instead.
    fn draw(&mut self, job: &Job) -> Result<PathBuf> {
        let animated = self.open(&job.page, job.canvas, job.zoom)?;
        if animated {
            self.seek(job)?;
        }
        let png = self.screenshot()?;
        let out = if animated {
            job.file.clone()
        } else {
            job.file.with_file_name("still.png")
        };
        let write = || -> std::io::Result<()> {
            if let Some(dir) = out.parent() {
                std::fs::create_dir_all(dir)?;
            }
            // One name per job: two tabs may find the same still page.
            let tmp = job.file.with_extension("part");
            std::fs::write(&tmp, &png)?;
            std::fs::rename(&tmp, &out)
        };
        match write() {
            Err(e) if !out.is_file() => {
                Err(anyhow!(e).context(format!("cannot write the HTML cache {}", out.display())))
            }
            _ => Ok(out),
        }
    }

    fn call(&mut self, method: &str, params: Value) -> Result<Value> {
        self.id += 1;
        let id = self.id;
        let msg = json!({ "id": id, "method": method, "params": params }).to_string();
        let lost = |e: tungstenite::Error| BrowserLost(format!("no answer to {method}: {e}"));
        self.ws.get_mut().until = Instant::now() + self.limit;
        self.ws.send(Message::text(msg)).map_err(lost)?;
        loop {
            let m = self.ws.read().map_err(lost)?;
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
        self.seeked = None;
        Ok(self.animated)
    }

    fn seek(&mut self, job: &Job) -> Result<()> {
        let first = match self.seeked {
            None => job.from,
            Some(last) if last < job.idx => job.from.max(last + 1),
            Some(_) => job.idx,
        };
        // Bounded, so a render resumed far into a page stays in the limits.
        let first = first.max(job.idx.saturating_sub(MAX_PASSED));
        let time = |i: u64| i as f64 / job.fps;
        let passed: Vec<f64> = (first..job.idx).map(time).collect();
        self.eval(&format!(
            "window.__fwSeek({}, {})",
            time(job.idx),
            json!(passed)
        ))?;
        self.seeked = Some(job.idx);
        Ok(())
    }

    fn screenshot(&mut self) -> Result<Vec<u8>> {
        let r = self.call(
            "Page.captureScreenshot",
            // Quicker PNG packing, same pixels.
            json!({ "format": "png", "fromSurface": true, "optimizeForSpeed": true }),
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
        self.jobs = None;
        let id = self.control.id + 1;
        let until = Instant::now() + Duration::from_secs(3);
        self.control.ws.get_mut().until = until;
        let _ = self.control.ws.send(Message::text(
            json!({ "id": id, "method": "Browser.close" }).to_string(),
        ));
        if let Some(child) = self.child.as_mut() {
            // A browser that lost a tab may not close by itself.
            while !self.lost && Instant::now() < until && matches!(child.try_wait(), Ok(None)) {
                std::thread::sleep(Duration::from_millis(20));
            }
            let _ = child.kill();
            let _ = child.wait();
        }
        // With the browser gone, a tab still drawing gets an error and ends.
        // One that hangs all the same is left behind; its call limit ends it.
        let until = Instant::now() + Duration::from_secs(2);
        for worker in self.workers.drain(..) {
            while !worker.is_finished() && Instant::now() < until {
                std::thread::sleep(Duration::from_millis(10));
            }
            if worker.is_finished() {
                let _ = worker.join();
            }
        }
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
fn launch(exe: &Path, profile: &Path, flags: &[&str]) -> Result<(Child, u16)> {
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
        .args(flags)
        .arg(format!("--user-data-dir={}", profile.display()))
        .arg("about:blank")
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()
        .with_context(|| format!("cannot start {}", exe.display()))?;
    let port_file = profile.join("DevToolsActivePort");
    let until = Instant::now() + Duration::from_secs(60);
    loop {
        if let Ok(s) = std::fs::read_to_string(&port_file)
            && let Some(p) = s.lines().next().and_then(|l| l.trim().parse().ok())
        {
            return Ok((child, p));
        }
        if Instant::now() > until || child.try_wait()?.is_some() {
            let _ = child.kill();
            let e = format!("{} did not start in headless mode", exe.display());
            return Err(BrowserLost(e).into());
        }
        std::thread::sleep(Duration::from_millis(50));
    }
}

/// Connection to the browser's first page.
fn connect(port: u16, limit: Duration) -> Result<Tab> {
    let list: Value = serde_json::from_str(&http_get(port, "/json/list", limit)?)?;
    let url = list
        .as_array()
        .and_then(|l| l.iter().find(|t| t["type"] == "page"))
        .and_then(|t| t["webSocketDebuggerUrl"].as_str())
        .ok_or_else(|| anyhow!("the browser has no page to draw on"))?
        .to_string();
    open_socket(port, &url, limit)
}

fn open_socket(port: u16, url: &str, limit: Duration) -> Result<Tab> {
    let stream = Timed::new(port, limit)?;
    let (ws, _) = tungstenite::client(url, stream)
        .map_err(|e| BrowserLost(format!("cannot talk to the browser: {e}")))?;
    Ok(Tab {
        ws,
        limit,
        id: 0,
        page: None,
        animated: false,
        seeked: None,
    })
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

fn http_get(port: u16, path: &str, limit: Duration) -> Result<String> {
    let mut s = Timed::new(port, limit)?;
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

    /// Playing a page draws ahead in several tabs. Each frame must show its
    /// own time and match the same frame drawn alone.
    #[test]
    fn playing_draws_every_frame_at_its_time() {
        if find_browser().is_none() {
            eprintln!("no browser, skipped");
            return;
        }
        let dir = tempfile::tempdir().unwrap();
        let page = dir.path().join("move.html");
        std::fs::write(
            &page,
            "<body style='margin:0;background:transparent'><style>@keyframes m{to{transform:translateX(200px)}}</style>\
             <div style='width:40px;height:40px;background:#f00;animation:m 1s linear both'></div>\
             <div id='r' style='height:20px;background:#00f'></div>\
             <script>r.style.width = 10 + Math.random() * 200 + 'px'</script></body>",
        )
        .unwrap();
        let mut playing = HtmlRenderer::default();
        let mut frames = Vec::new();
        for i in 0..30 {
            let f = playing
                .frame(dir.path(), &page, (320, 90), 1.0, 30.0, i as f64 / 30.0)
                .unwrap();
            frames.push(f.rgba);
        }
        for i in 1..30 {
            assert_ne!(frames[i], frames[i - 1], "frame {i} did not move");
        }
        let other = tempfile::tempdir().unwrap();
        let mut alone = HtmlRenderer::default();
        for i in [29, 17, 8, 0] {
            let f = alone
                .frame(other.path(), &page, (320, 90), 1.0, 30.0, i as f64 / 30.0)
                .unwrap();
            assert!(f.rgba == frames[i], "frame {i} differs when drawn alone");
        }
    }

    /// The graphics card a WebGL page gets, asked in a browser with `flags`.
    fn webgl_renderer(exe: &Path, flags: &[&str]) -> String {
        let profile = tempfile::Builder::new()
            .prefix("fw-html-")
            .tempdir()
            .unwrap();
        let (mut child, port) = launch(exe, profile.path(), flags).unwrap();
        let mut tab = connect(port, Limits::default().call).unwrap();
        let name = tab
            .eval(
                "(() => { const g = document.createElement('canvas').getContext('webgl'); \
                 const x = g && g.getExtension('WEBGL_debug_renderer_info'); \
                 return x ? g.getParameter(x.UNMASKED_RENDERER_WEBGL) : 'none' })()",
            )
            .unwrap();
        let _ = tab.call("Browser.close", json!({}));
        let _ = child.kill();
        let _ = child.wait();
        name.as_str().unwrap().to_string()
    }

    /// A graphics card that draws WebGL in a plain headless browser also
    /// draws it with our flags.
    #[test]
    fn drawing_flags_leave_webgl_on_the_graphics_card() {
        let Some(exe) = find_browser() else {
            eprintln!("no browser, skipped");
            return;
        };
        if cfg!(target_os = "linux") {
            return; // may need --no-sandbox; the flags are the same
        }
        let plain = webgl_renderer(&exe, &[]);
        let software = ["none", "SwiftShader", "Basic Render", "llvmpipe"];
        if !software.iter().any(|s| plain.contains(s)) {
            assert_eq!(webgl_renderer(&exe, &DRAW_FLAGS), plain);
        }
    }

    /// What a WebGL canvas shows ends up in the frame.
    #[test]
    fn a_webgl_page_shows_in_the_frame() {
        if find_browser().is_none() {
            eprintln!("no browser, skipped");
            return;
        }
        let dir = tempfile::tempdir().unwrap();
        let page = dir.path().join("gl.html");
        std::fs::write(
            &page,
            "<body style='margin:0;background:transparent'><canvas id='c' width='64' height='32' style='display:block'></canvas>\
             <script>const g = c.getContext('webgl');\
             function fwSeek(t) { g.clearColor(t, 1, 0, 1); g.clear(g.COLOR_BUFFER_BIT) }</script></body>",
        )
        .unwrap();
        let mut r = HtmlRenderer::default();
        for (t, red) in [(0.0, 0u8), (1.0, 255)] {
            let f = r.frame(dir.path(), &page, (64, 32), 1.0, 30.0, t).unwrap();
            let px = &f.rgba[(16 * 64 + 32) * 4..][..4];
            assert!(
                px[0].abs_diff(red) <= 8 && px[1] >= 247 && px[2] <= 8 && px[3] == 255,
                "at {t} s: {px:?}"
            );
        }
    }

    /// Three tabs draw every third frame or so, but each passes through all of
    /// them: the bar is as long as the number of times the tab has seen.
    #[test]
    fn a_playing_tab_passes_through_every_frame() {
        if find_browser().is_none() {
            eprintln!("no browser, skipped");
            return;
        }
        let dir = tempfile::tempdir().unwrap();
        let page = dir.path().join("seen.html");
        std::fs::write(
            &page,
            "<body style='margin:0;background:transparent'><div id='r' style='width:0;height:20px;background:#00f'></div>\
             <script>const seen = new Set(); window.fwSeek = (t) => { seen.add(Math.round(t * 30)); r.style.width = seen.size * 8 + 'px' }</script></body>",
        )
        .unwrap();
        let mut playing = HtmlRenderer::default();
        for i in 0..12 {
            let f = playing
                .frame(dir.path(), &page, (128, 20), 1.0, 30.0, i as f64 / 30.0)
                .unwrap();
            let length = f.rgba[..128 * 4].chunks(4).filter(|p| p[3] > 0).count();
            assert_eq!(length, (i + 1) * 8, "frame {i}");
        }
    }
}

#[cfg(test)]
mod stall_tests {
    //! A stand-in for the browser's DevTools port that stops answering.

    use std::net::TcpListener;
    use std::sync::atomic::{AtomicUsize, Ordering};

    use super::*;

    #[derive(Clone, Copy, PartialEq)]
    enum Screenshot {
        Silent,
        /// Sends events all the time, but never the answer.
        Chatty,
        /// Silent for the first one only.
        SilentOnce,
    }

    struct Fake {
        port: u16,
        /// How often a browser was started on it.
        starts: Arc<AtomicUsize>,
    }

    fn fake(mode: Screenshot) -> Fake {
        let server = TcpListener::bind("127.0.0.1:0").unwrap();
        let port = server.local_addr().unwrap().port();
        let starts = Arc::new(AtomicUsize::new(0));
        let shots = Arc::new(AtomicUsize::new(0));
        let count = starts.clone();
        std::thread::spawn(move || {
            for stream in server.incoming().flatten() {
                let (count, shots) = (count.clone(), shots.clone());
                std::thread::spawn(move || serve(stream, port, mode, &count, &shots));
            }
        });
        Fake { port, starts }
    }

    fn serve(
        mut stream: TcpStream,
        port: u16,
        mode: Screenshot,
        starts: &AtomicUsize,
        shots: &AtomicUsize,
    ) {
        let mut head = [0u8; 10];
        while stream
            .peek(&mut head)
            .is_ok_and(|n| n > 0 && n < head.len())
        {
            std::thread::sleep(Duration::from_millis(1));
        }
        if &head == b"GET /json/" {
            let mut request = Vec::new();
            let mut byte = [0u8];
            while !request.ends_with(b"\r\n\r\n") && stream.read_exact(&mut byte).is_ok() {
                request.push(byte[0]);
            }
            starts.fetch_add(1, Ordering::SeqCst);
            let body = json!([{ "type": "page",
                "webSocketDebuggerUrl": format!("ws://127.0.0.1:{port}/devtools/page/0") }])
            .to_string();
            let _ = write!(
                stream,
                "HTTP/1.1 200 OK\r\nContent-Length: {}\r\n\r\n{body}",
                body.len()
            );
            return;
        }
        let Ok(mut ws) = tungstenite::accept(stream) else {
            return;
        };
        while let Ok(m) = ws.read() {
            let Message::Text(txt) = m else { continue };
            let v: Value = serde_json::from_str(txt.as_str()).unwrap();
            let result = match v["method"].as_str().unwrap_or_default() {
                "Target.createTarget" => json!({ "targetId": "1" }),
                "Runtime.evaluate" => {
                    let ready = v["params"]["expression"] == "document.readyState";
                    let value = if ready {
                        json!("complete")
                    } else {
                        json!(true)
                    };
                    json!({ "result": { "value": value } })
                }
                "Page.captureScreenshot" => {
                    let first = shots.fetch_add(1, Ordering::SeqCst) == 0;
                    match mode {
                        Screenshot::Silent => continue,
                        Screenshot::SilentOnce if first => continue,
                        Screenshot::SilentOnce => json!({ "data": red_png() }),
                        Screenshot::Chatty => {
                            let event = json!({ "method": "Page.lifecycleEvent" }).to_string();
                            while ws.send(Message::text(event.clone())).is_ok() {
                                std::thread::sleep(Duration::from_millis(20));
                            }
                            return;
                        }
                    }
                }
                _ => json!({}),
            };
            let answer = json!({ "id": v["id"], "result": result }).to_string();
            if ws.send(Message::text(answer)).is_err() {
                return;
            }
        }
    }

    fn red_png() -> String {
        let mut out = Vec::new();
        let mut enc = png::Encoder::new(&mut out, 1, 1);
        enc.set_color(png::ColorType::Rgba);
        let mut writer = enc.write_header().unwrap();
        writer.write_image_data(&[255, 0, 0, 255]).unwrap();
        writer.finish().unwrap();
        base64::engine::general_purpose::STANDARD.encode(out)
    }

    fn renderer(fake: &Fake, call: u64, frame: u64) -> HtmlRenderer {
        HtmlRenderer {
            limits: Limits {
                call: Duration::from_millis(call),
                frame: Duration::from_millis(frame),
            },
            stand_in: Some(fake.port),
            ..Default::default()
        }
    }

    fn draw(r: &mut HtmlRenderer, dir: &Path) -> Result<HtmlFrame> {
        r.frame(dir, &dir.join("page.html"), (1, 1), 1.0, 30.0, 0.0)
    }

    /// Asks a stand-in for a frame it never draws and checks the outcome.
    fn gives_up(mode: Screenshot, call: u64, frame: u64) {
        let dir = tempfile::tempdir().unwrap();
        let fake = fake(mode);
        let start = Instant::now();
        let mut r = renderer(&fake, call, frame);
        let e = draw(&mut r, dir.path()).err().expect("no picture can come");
        assert!(e.is::<BrowserLost>(), "{e:#}");
        assert!(format!("{e:#}").contains("after 3 tries"), "{e:#}");
        assert_eq!(fake.starts.load(Ordering::SeqCst), TRIES as usize);
        drop(r);
        assert!(
            start.elapsed() < Duration::from_secs(60),
            "{:?}",
            start.elapsed()
        );
    }

    #[test]
    fn a_silent_browser_fails_the_frame() {
        gives_up(Screenshot::Silent, 2_000, 30_000);
    }

    #[test]
    fn events_do_not_push_back_the_call_limit() {
        gives_up(Screenshot::Chatty, 2_000, 30_000);
    }

    /// The tab hangs in a call far longer than the test: the frame limit must
    /// still end the wait, and dropping the browser must not wait for it.
    #[test]
    fn drop_ends_while_a_tab_hangs() {
        gives_up(Screenshot::Silent, 600_000, 500);
    }

    #[test]
    fn a_frame_is_asked_again_after_a_stall() {
        let dir = tempfile::tempdir().unwrap();
        let fake = fake(Screenshot::SilentOnce);
        let mut r = renderer(&fake, 3_000, 30_000);
        let f = draw(&mut r, dir.path()).unwrap();
        assert_eq!(f.rgba, [255, 0, 0, 255]);
        assert_eq!(fake.starts.load(Ordering::SeqCst), 2);
    }

    #[test]
    fn a_failed_frame_drawn_ahead_counts_as_a_try() {
        let dir = tempfile::tempdir().unwrap();
        let fake = fake(Screenshot::Silent);
        let limits = renderer(&fake, 2_000, 30_000).limits;
        let mut b = Browser::attach(fake.port, None, None, limits).unwrap();
        let file = dir.path().join("00000001.png");
        b.request(Job {
            page: dir.path().join("page.html"),
            canvas: (1, 1),
            zoom: 1.0,
            from: 0,
            idx: 0,
            fps: 30.0,
            file: file.clone(),
        })
        .unwrap();
        let mut tries = HashMap::new();
        let until = Instant::now() + Duration::from_secs(30);
        while b.busy.contains(&file) && Instant::now() < until {
            std::thread::sleep(Duration::from_millis(20));
            b.collect(&mut tries);
        }
        assert_eq!(tries.get(&file), Some(&1));
        assert!(b.lost, "the browser must be started again");
    }
}
