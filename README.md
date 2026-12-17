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
  - everything in one step (`social`), with the music dipping under speech
- **Sound from code.** `sfx` makes whooshes, hits, risers, pops and more, plus a demo song, without sample files, and places each one so its hit lands exactly on a given time. `duck` turns music down under speech, and `render --loudness -10.5` masters the sound to a set loudness with a true-peak limiter. See [Sound](#sound).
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
| Sound | `sfx`, `duck`, `loudness` |
| Plugins | `plugins`, `plugin-new`, `plugin-check`, `doctor` |

`framewave <command> --help` shows the options. Every command prints JSON or short text, so it is easy to script.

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

## Sound

Sound effects and a demo song are made from code: no sample files, nothing to download, and the same options always give the same sound. Every sound has a hit (its peak, impact, end or drop), and `sfx` places it so that the hit lands exactly on `--at`:

```sh
framewave sfx clip.fw.json whoosh --at 1.2,4.8 --pan lr   # two whooshes sweeping left to right
framewave sfx clip.fw.json riser --dur 3 --at 8           # rises for 3 s and ends at 8 s
framewave sfx clip.fw.json beat --bpm 124 --drop 9        # the demo song, its drop on bar 9
framewave sfx hit.wav hit --pitch -5                      # only the file (48 kHz stereo WAV)
framewave sfx --list                                      # kinds, defaults and hit times
```

| Kind | Sound | Length |
|---|---|---|
| `whoosh` | air rushing past, hits at its loudest point | 0.6 s |
| `swish` | a short, bright whoosh for quick moves | 0.22 s |
| `hit` | impact with a falling tone and sub | 0.6 s |
| `boom` | deep sub boom | 1.1 s |
| `riser` | noise and a tone rising, ends on the cue | 2 s |
| `pop` | bubbly pop | 0.04 s |
| `click` | tiny UI click | 0.008 s |
| `glitch` | stuttering, bit-crushed noise | 0.25 s |
| `tick` | clock or typing tick | 0.04 s |
| `snare` | snare drum | 0.25 s |
| `flash` | camera-flash zap | 0.35 s |
| `beat` | demo song: intro, 4-bar build with a snare roll and a riser, a drop with kick, sub bass on four chords, clap and hats, then 4 bars of outro without kick that fade out; it hits on the drop | 24 bars |

Options: `--dur` (seconds), `--gain` (dB), `--pitch` (semitones), `--seed` (another take of the same sound), `--pan` (-1 left to 1 right, or `lr`/`rl` to sweep across), `--track`; for `beat` also `--bpm`, `--bars` and `--drop`. The files go to `sfx/` next to the project and are reused when the options match. Effects share the audio tracks that hold only effects; the song gets a track of its own.

`duck` turns music down while someone speaks: 12 dB under speech, going down 0.15 s before and back up 0.4 s after, while short pauses stay down (`--amount`, `--attack`, `--release`). It finds the music and the voice tracks by itself, or takes them from `--music` (a clip or track) and `--voice v1,a2`. Speech comes from the transcript after `transcribe`, else from the sound of the voice tracks. `--threshold -40` (dBFS, -90 to -1) sets how loud speech is and always listens to the sound; use it after speed changes, which leave the transcript's word times behind. When no speech is found, `duck` says so and leaves the music as it is. The dips are normal volume keys, so you can change them by hand; running `duck` again replaces them. `social --music` ducks its music by itself, after the look, so the dips follow the look's speed curves (`--music-volume`, `--no-duck`).

Loudness mastering makes every export equally loud. Set it per export or once in the project (`apply clip.fw.json '[{"op":"set_settings","loudness":-10.5}]'`):

| For | Loudness | True peak |
|---|---|---|
| TikTok, Reels, Shorts | `render --loudness -10.5` | -1.5 dBTP (the default) |
| YouTube | `render --loudness -14` | -1.5 dBTP |

The mix is measured like a broadcast meter (EBU R128, ITU-R BS.1770-4), turned up or down to the target in one step, and a true-peak limiter (4× oversampled, 5 ms look-ahead) holds the peaks under `--true-peak`. The AAC encoder pushes the peaks up and takes a little loudness away, so the finished file is measured too: when it misses, the sound is encoded again (at most twice more, peaks first) with the limit or the target moved by what the encoder changed, and the closest file is kept. The render report has the numbers before and after. `framewave loudness file.mp4` measures any file or project. Without a target the mix stays exactly as it is. Targets go from -40 to -5 LUFS and the ceiling from -9 to 0 dBTP; `validate` reports other values in a hand-edited project, and `render` refuses them.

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
