# Framewave

An open-source video editor for people **and** AI agents.

The editing engine is written in Rust. Pictures are rendered on the GPU (wgpu), and FFmpeg handles every file format. A video is a plain JSON project file. You can edit it from the command line, from scripts, or from an AI agent over MCP. Every edit can be undone.

```sh
framewave new clip.fw.json --media talk.mp4 --preset vertical
framewave social clip.fw.json --music song.mp3 --look clean   # vertical, cut pauses + "um"s, captions, music
framewave sheet clip.fw.json                                  # one PNG of the whole edit
framewave render clip.fw.json -o clip.mp4
```

> Status: **v0.3**. The engine, CLI, MCP server and the desktop app are ready. New in 0.3: keyframes with eases in the app, CapCut-style animation presets, masks, keys, blend modes and speed ramps, pro edits (slip, roll, paste style, detach audio), TikTok-style looks and HTML/CSS layers.

## Why

- **Fast on big files.** The GPU compositor plus hardware decode exports 4K→1080p at about 2× realtime on a GTX 1060. 4K+ footage gets 540p proxies automatically for previews.
- **Any size and direction.** Landscape, 9:16, 1:1, 4:5 and 4K presets, or any custom size. `reframe` turns a landscape video into a vertical one and follows the action.
- **Made for AI agents.** 44 tools, each with a JSON schema. `info` prints the timeline as short text instead of big JSON. `frame` and `sheet` send images back so the agent can see its edit. Errors tell the agent what to do next. In our test, Claude Haiku edited a talking-head video to a finished vertical clip in 16 steps.
- **Smart edits that run offline:**
  - cut pauses (`silence`)
  - edit by text (`transcribe`, then `cut-words`, including filler words)
  - burn-in captions (`captions`), with karaoke words synced to the speech (`--words karaoke`)
  - auto vertical (`reframe`)
  - beat detection and cutting to music (`beats`, `beatcut`)
  - a social-media look synced to the beat (`look`): `clean`, `full`, `velocity` (pieces of two beats that shoot in fast and land on normal speed), `montage` (punch on every beat, whip cuts, speed curves, shake on drops) or `cine` (calm hard cuts, dark contrast grade, grain)
  - everything in one step (`social`)
- **One-click animations like CapCut.** 18 in/out presets (pop, slide, whip, drop, bounce, wipe, blur...), 8 loops (pulse, float, wiggle, shake...) and 6 text animations (typewriter, word by word, pop, karaoke). `animate clip.fw.json c1 --in pop --loop pulse --text karaoke`. They stack on top of keyframes.
- **After Effects tools.** Masks (rectangle or ellipse, soft edge, round corners, invert), green screen keying with spill removal, luma key, and 13 blend modes (overlay, soft light, hard light, darken, lighten, difference, exclusion, color dodge, color burn, plus add, screen, multiply). Speed ramps like CapCut's curves: `ramp clip.fw.json c1 montage` (also hero, bullet, flash_in, flash_out, speed_up, slow_down, jump_cut) keeps the same footage, changes the clip length and moves later clips along.
- **Pro edits.** `slip` shows other footage in the same spot, `roll` moves the cut between two clips, `style` copies the look of one clip to others (like paste attributes), and `detach` puts the sound of a video on its own track for J and L cuts.
- **HTML/CSS layers.** `html --code '<div class="card">…</div>'` (or `--file page.html`) puts a web page on the timeline: titles, lower thirds, charts, cards. Edge or Chrome draws it headless on a transparent background at the canvas size, CSS animations play frame by frame on the timeline, and a page can define `window.fwSeek(t)` for its own JavaScript timeline. Frames are cached in `.framewave/html`, so the second render is quick. Animate, blend and style the layer like any clip.
- **Plugins are one folder.** An effect or transition is a `plugin.toml` plus a WGSL shader. Drop the folder in and it works, with no rebuild. 18 are built in: blur, glow, grade, grain, glitch, shake, zoom, whip, wipe, flash, and more.

## Install

You need **FFmpeg** and a GPU with Vulkan, DX12 or Metal. Framewave finds FFmpeg through `FRAMEWAVE_FFMPEG`, next to its own program file, or on `PATH` (Windows: `winget install Gyan.FFmpeg`).

**Download:** the [latest release](https://github.com/QDHShamiro/framewave/releases/latest) has the Windows setup (installs for your user, no admin), a `.deb` and an AppImage for Linux, and CLI-only zips. The app installs the `framewave` CLI next to itself.

**From source:**

```sh
cargo install --git https://github.com/QDHShamiro/framewave framewave
framewave doctor     # checks ffmpeg, encoders, GPU, whisper, plugins
```

Captions and text-based editing also need a whisper command. That can be [openai-whisper](https://github.com/openai/whisper) (`pip install openai-whisper`, then `whisper` is on `PATH`), or any command with the same flags (`<media> --model <m> --word_timestamps True --output_format json --output_dir <dir>`), set through `FRAMEWAVE_WHISPER`, e.g. a whisper.cpp wrapper script.

## Speed

Same job in both tools: a 10 s 4K clip to 1080p30 MP4 with sound and a title, CRF 18, software encoder (`bench/vs-hyperframes.sh`).

| Tool | Time | Speed |
|---|---|---|
| Framewave 0.2 | 4.3 s | 2.4× realtime |
| HyperFrames 0.10.10 | 46.2 s | 0.2× realtime |

Framewave was about 11× faster. Measured on a Windows 11 PC with a GTX 1060. HyperFrames draws each frame in headless Chrome; Framewave composites on the GPU and streams frames straight to FFmpeg. Run the script to check it on your machine.

## Desktop app

The app plays the timeline with sound, and you edit it with the mouse: drag clips to move them, drag their edges to trim, <kbd>S</kbd> splits at the playhead. Video clips show thumbnails of their frames. The inspector edits a clip's position, size, rotation, opacity, speed and speed ramp, blend mode (13 modes), sound, effects and transitions. Every value has a ◆ button like the stopwatch in After Effects: it sets a keyframe at the playhead, and moving the slider on an animated value writes a new key. Pick a curve per key (ease in/out, sine, back, expo, bounce, elastic, hold); ◀ ▶ jump between keys, and the selected clip shows its keys as diamonds on the timeline. The **Animation** panel has In, Out, Loop and Text tabs: hover a tile to see the preset, click it to use it, click again to remove it. **Copy style** and **Paste style** move a whole look from one clip to another, and **Detach audio** puts a video's sound on its own track. The **AI edit** menu runs the smart edits (silence, captions, vertical, social, and the clean, velocity, montage and cinematic looks). **Add media** also takes `.html` pages. Drop a video on the window to start.

The app uses the same tools as the CLI and the AI agents. So you can let Claude or Codex edit over MCP while the app is open, and every edit shows up live. Undo works for both.

```sh
cd app && npm ci && npm run build && cd ..
cargo run --release -p framewave-app -- my.fw.json
```

For frontend hot reload, run `npm run dev` in `app/` and `cargo run -p framewave-app --no-default-features`.

Linux needs the WebKitGTK libraries: `libwebkit2gtk-4.1-dev libgtk-3-dev librsvg2-dev libxdo-dev libasound2-dev`.

| Key | Action |
|---|---|
| <kbd>Space</kbd> | Play / pause |
| <kbd>S</kbd> | Split at the playhead (the selected clips, or all clips under it) |
| <kbd>Del</kbd> / <kbd>Shift</kbd>+<kbd>Del</kbd> | Delete / delete and close the gap |
| <kbd>Ctrl</kbd>+<kbd>Z</kbd> / <kbd>Ctrl</kbd>+<kbd>Shift</kbd>+<kbd>Z</kbd> | Undo / redo |
| <kbd>←</kbd> <kbd>→</kbd> (<kbd>Shift</kbd>) | One frame (one second) |
| <kbd>Ctrl</kbd>+wheel, <kbd>+</kbd> <kbd>-</kbd> <kbd>0</kbd> | Zoom the timeline, <kbd>0</kbd> fits |
| <kbd>Ctrl</kbd>+<kbd>O</kbd> / <kbd>I</kbd> / <kbd>E</kbd> | Open / add media / export |

## Use it from an AI agent (MCP)

```sh
claude mcp add framewave -- framewave mcp          # Claude Code
codex mcp add framewave -- framewave mcp           # Codex
```

Every tool tells the client whether it only reads, and none of them go online. Project edits count as safe because each one can be undone. For `codex exec` (no one there to approve), let Codex run the tools without asking:

```toml
# ~/.codex/config.toml
[mcp_servers.framewave]
command = "framewave"
args = ["mcp"]
default_tools_approval_mode = "approve"
```

Or put this in any MCP client config:

```json
{ "mcpServers": { "framewave": { "command": "framewave", "args": ["mcp"] } } }
```

The server tells the agent its work loop: `new`/`info` → edit → `sheet` to check → `render`. [AGENTS.md](AGENTS.md) and [skills/framewave/SKILL.md](skills/framewave/SKILL.md) have the full guide for agents.

## Commands

| Group | Commands |
|---|---|
| Project | `new`, `info`, `validate`, `undo`, `redo`, `schema` |
| Edit | `add`, `text`, `split`, `trim`, `move`, `delete`, `cut`, `set`, `keyframe`, `animate`, `ramp`, `slip`, `roll`, `style`, `detach`, `html`, `effect`, `transition`, `apply` (many ops at once) |
| Look & export | `probe`, `frame`, `sheet`, `render`, `proxy` |
| Smart | `silence`, `transcribe`, `transcript`, `cut-words`, `captions`, `beats`, `beatcut`, `reframe`, `look`, `social` |
| Plugins | `plugins`, `plugin-new`, `plugin-check`, `doctor` |

`framewave <command> --help` shows the options. Every command prints JSON or short text, so it is easy to script.

## Enhance

`enhance` makes footage look and sound cleaner without the over-processed look. It first measures each clip (noise, softness, exposure, colour cast, banding, camera shake, audio noise floor, loudness, mains hum) and then fixes only what stands out, gently. Every step is also a flag, so you can do exactly what you want instead.

```sh
framewave enhance my.fw.json --dry-run              # measure and plan, change nothing
framewave enhance my.fw.json                        # auto, every video clip
framewave enhance my.fw.json --clip c1 --stabilize --fps 60
framewave enhance my.fw.json --sharpen 0.3          # change one step, keep the others
framewave enhance my.fw.json --off                  # back to the original
```

| Flag | What it does |
|---|---|
| `--auto` | Measure and plan every step (the default without step flags); step flags then override the plan |
| `--denoise off\|light\|medium\|strong` | Denoise (hqdn3d; nlmeans for strong) as strong as the noise measured at full size |
| `--sharpen 0..1` | Natural sharpening (RCAS) that backs off on noise and limits halos |
| `--deband` | Smooths 8-bit banding in skies and walls; hard edges stay |
| `--color auto\|off` | White balance in linear light (at most ±10 %), black and white points, a little saturation when the picture is flat |
| `--stabilize` | Two-pass vidstab with smoothing and a small zoom to hide the edges (deshake when vidstab is missing) |
| `--fps 60` | New frames by motion interpolation; never automatic. Set the project to 60 fps to see them |
| `--audio clean\|off` | 80 Hz high-pass for speech, notches for 50/60 Hz hum, noise reduction when the noise floor is high |
| `--loudness -14` | Two-pass loudness normalisation to a LUFS target |
| `--clip c1` / `--off` / `--dry-run` | One clip / restore the original / plan only |

Sharpen, deband and colour become GPU effects on the clip (`sharpen`, `deband`, `levels`), so you can fine-tune them later. Denoise, stabilise, new frames and audio clean-up are baked once by FFmpeg into `.framewave/enhanced/<hash>.mkv` (H.264 CRF 14, FLAC audio), only for the part of the clip in use plus 1 s on each side. The clip keeps its original file in `enhance`: a new run starts from the source, the same settings reuse the baked file, and `--off` restores media, in point and effects exactly. Each run is one undo step, and `validate` warns when a trimmed clip leaves the baked part. The answer lists the measurements, every planned step with its reason, and how long baking took.

The `sharpen` plugin is a port of RCAS from AMD FidelityFX Super Resolution 1, MIT licence, Copyright (c) 2021 Advanced Micro Devices, Inc. (see `plugins/sharpen/LICENSE`).

## The project file

```json
{
  "settings": { "width": 1080, "height": 1920, "fps": 30 },
  "tracks": [
    { "id": "v1", "kind": "video", "clips": [
      { "id": "c1", "src": "talk.mp4", "start": 0, "duration": 4.2, "in": 1.5,
        "effects": [{ "plugin": "grade", "params": { "contrast": 1.1 } }] }
    ] }
  ]
}
```

Times are in seconds. Media paths are relative to the project folder. Any field can be animated with keyframes. `framewave schema project` prints the full JSON Schema.

## Write a plugin

```sh
framewave plugin-new my_effect            # creates ~/.framewave/plugins/my_effect
framewave plugin-check ~/.framewave/plugins/my_effect
framewave effect clip.fw.json c1 my_effect --param amount=0.7
```

See [docs/plugins.md](docs/plugins.md).

## Layout

| Crate | What it does |
|---|---|
| `fw-core` | Project model, edit ops, undo, validation, keyframes |
| `fw-media` | FFmpeg decode/encode/probe, audio, proxies |
| `fw-plugins` | Plugin loading and shader checks (naga) |
| `fw-render` | GPU compositor, text, export |
| `fw-ai` | Silence, beats, transcript, captions, reframe, looks |
| `framewave` | CLI and MCP server (also a library: the tool table) |
| `framewave-app` | Desktop app (Tauri 2): preview frame server, audio clock, file watcher |
| `app/` | Desktop app UI (Svelte 5 + Vite) |

## License

Dual-licensed under [MIT](LICENSE-MIT) or [Apache-2.0](LICENSE-APACHE), at your choice. Bundled fonts are under the SIL Open Font License (see `assets/fonts`).
