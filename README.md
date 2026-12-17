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
- **Made for AI agents.** 46 tools, each with a JSON schema. `info` prints the timeline as short text instead of big JSON. `frame` and `sheet` send images back so the agent can see its edit. Errors tell the agent what to do next. In our test, Claude Haiku edited a talking-head video to a finished vertical clip in 16 steps.
- **Smart edits that run offline:**
  - cut pauses (`silence`)
  - edit by text (`transcribe`, then `cut-words`, including filler words)
  - burn-in captions (`captions`), with karaoke words synced to the speech (`--words karaoke`)
  - auto vertical (`reframe`) that keeps faces whole in the crop
  - face tracking on your PC (`face`), no cloud and no Python
  - beat detection and cutting to music (`beats`, `beatcut`, `markers`). `beats` finds the tempo, beats, bar starts (`downbeats`), onsets, the drop (where the bass comes in, with `drop_db` and `drop_confident`) and the song's sections (`calm`, `build`, `drop`, `outro`). `--mark` writes them as timeline markers (`beat`, `downbeat`, `drop`, `section:<kind>`), into the source project or `--into PROJECT` for a music file, with `--offset S` when the music starts later. They carry `auto: true`, and running it again replaces only those; your own markers stay, also ones labelled `drop` or `beat`. `info` counts the beat grid instead of listing it. `markers` lists them as JSON and adds (`--add 12.5:chorus`), removes (`--remove 12.5`, nearest within a frame) or clears them (`--clear section:*`, `--clear all`)
  - `beatcut` cuts on whole frames and never after the beat (`--early N` cuts N frames sooner). Shot lengths come from `--every` (default 2 beats) or `--pattern 2,2,1,1`, starting `--offset N` beats in or on the first bar (`--downbeats`). With a clear drop it cuts twice as fast in builds and drops and puts a cut on every drop and section start (`--no-sections` keeps one speed). Each shot shows footage not shown before until all of it is used (`repeats` in the result counts the rest); a still is one shot's worth, and a file given twice counts once. The videos are muted unless `--keep-audio`
  - a social-media look synced to the beat (`look`): `clean`, `full`, `velocity` (pieces of two beats that shoot in fast and land on normal speed), `montage` (punch on every beat, whip cuts, speed curves, shake on drops) or `cine` (calm hard cuts, dark contrast grade, grain)
  - everything in one step (`social`), with the music dipping under speech
- **Sound from code.** `sfx` makes whooshes, hits, risers, pops and more, plus a demo song, without sample files, and places each one so its hit lands exactly on a given time. `duck` turns music down under speech, and `render --loudness -10.5` masters the sound to a set loudness with a true-peak limiter. See [Sound](#sound).
- **One-click animations like CapCut.** 18 in/out presets (pop, slide, whip, drop, bounce, wipe, blur...), 8 loops (pulse, float, wiggle, shake...) and 11 text animations (typewriter, word by word, pop, karaoke, blur in, reveal, wave, glitch, bounce...). `animate clip.fw.json c1 --in pop --loop pulse --text karaoke`. They stack on top of keyframes.
- **Clean, modern text.** Text can have a gradient fill, a soft drop shadow and a glow: `text clip.fw.json "BIG NEWS" --fill "linear(#ff5f6d,#ffc371)" --shadow --glow "#ffffff,24,2" --motion bounce`. `--shadow` and `--glow` alone give a good default look; `--shadow COLOR,X,Y,BLUR` and `--glow COLOR,RADIUS,STRENGTH` (strength up to 4 for neon) tune them.
- **After Effects tools.** Masks (rectangle or ellipse, soft edge, round corners, invert), green screen keying with spill removal, luma key, and 13 blend modes (overlay, soft light, hard light, darken, lighten, difference, exclusion, color dodge, color burn, plus add, screen, multiply). Speed ramps like CapCut's curves: `ramp clip.fw.json c1 montage` (also hero, bullet, flash_in, flash_out, speed_up, slow_down, jump_cut) keeps the same footage, changes the clip length and moves later clips along.
- **Pro edits.** `slip` shows other footage in the same spot, `roll` moves the cut between two clips, `style` copies the look of one clip to others (like paste attributes), and `detach` puts the sound of a video on its own track for J and L cuts.
- **Vector shapes.** `shape clip.fw.json star --fill none --stroke "#ffcc00" --draw 1` adds a rectangle (round corners), ellipse, line, star, polygon or pie slice. The GPU draws it, so it stays sharp at any size. Fill and outline take a colour or a linear or radial gradient, outlines can be dashed, and trim paths like in After Effects draw the outline on (`--draw`, or keyframe `shape.trim_end`). Size, corner radius, outline width and the trims take keyframes; move, animate, blend and add effects to a shape like any clip.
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

Face tracking needs the YuNet face model once:

```sh
framewave setup face     # downloads 230 KB (MIT) to ~/.framewave/models and checks its SHA-256
framewave setup list     # shows what is installed
```

The model runs on the CPU inside Framewave (tract), with no Python and no cloud. `FRAMEWAVE_HOME` moves `~/.framewave`. Then `face clip.fw.json` lists the faces per clip (count, main face, share of samples with a face; cached in `.framewave/faces`), and `reframe` aims the crop at the main face, with headroom, wherever there is one. `reframe --faces on` fails without the model, `--faces off` only follows motion and detail, and the default `auto` uses faces when the model is installed.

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

Every tool tells the client whether it only reads and whether it goes online (only `setup` and `sticker` do: `setup` downloads a checked model, `sticker` fetches emoji that are not built in). Project edits count as safe because each one can be undone. For `codex exec` (no one there to approve), let Codex run the tools without asking:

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
| Edit | `add`, `text`, `shape`, `sticker`, `stickers` (names to pick from), `split`, `trim`, `move`, `delete`, `cut`, `set`, `keyframe`, `animate`, `punch`, `shake`, `ramp`, `slip`, `roll`, `style`, `detach`, `html`, `effect`, `transition`, `apply` (many ops at once) |
| Look & export | `probe`, `frame`, `sheet`, `render`, `proxy` |
| Smart | `silence`, `transcribe`, `transcript`, `cut-words`, `captions`, `beats`, `markers`, `beatcut`, `reframe`, `face`, `look`, `social` |
| Sound | `sfx`, `duck`, `loudness` |
| Plugins & setup | `plugins`, `plugin-new`, `plugin-check`, `doctor`, `setup` |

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

## Stickers

`sticker` puts icons and emoji on the timeline and lets them pop in; `stickers` finds their names. Every [Lucide](https://lucide.dev) icon (2,199 in v1.94.0) and 381 popular [Noto Emoji](https://github.com/googlefonts/noto-emoji) are built in. Any other emoji is downloaded once, from the same pinned Noto commit, into `~/.framewave/stickers/noto/` (`stickers` marks these `built_in: false`; flags are not available). SVG files work as stickers and with `add`. They are drawn at the size they show on screen, so they stay sharp when they are small and when they grow.

```sh
framewave stickers --search heart                        # icons and emoji with "heart" in the name
framewave sticker clip.fw.json heart,flame,star --at 2   # a row of white icons, 0.1 s apart
framewave sticker clip.fw.json 🔥 --at 4 --pop loud --size 0.25 --exit shrink
framewave sticker clip.fw.json "red heart,emoji:rocket" --x 300 --y -200
framewave sticker clip.fw.json bell --color "#ffd400" --stroke 3
```

Name a sticker by Lucide name (`heart`), emoji (`🔥`), emoji name (`fire`, `red heart`) or `.svg` file. When a name is both an icon and an emoji, the icon wins; `icon:` or `emoji:` in front decides (`emoji:rocket`). `--size` is a share of the canvas's shorter side (default 0.15), `--x`/`--y` are pixels from the centre, and a row of stickers is centred there, 1.25 sizes apart, each one `--stagger` seconds (0.1) after the one before. Icons are white unless `--color #RRGGBB` is given and take `--stroke` (0.25 to 8; Lucide draws with 2). Emoji keep their colours. Every key lands on a frame:

| `--pop` | What it does |
|---|---|
| `clean` (default) | grows to 108 % in 4 frames, settles over 5 more, fades in over 2 |
| `loud` | grows to 118 % in 4 frames and settles over 6, turns in from -12° and rises 30 px (at 1080p) |
| `none` | just appears |

`--exit shrink` swells a little, then shrinks away over 5 frames and is gone on the sticker's last frame; `cut` (default) just ends. The SVG is saved in `stickers/` next to the project. Stickers that would overlap in time go on their own tracks (`Stickers`, `Stickers 2`, ...), made on top of the others. To place any picture by hand, `add` takes `--x`, `--y` and `--scale`.

Licences: Lucide is ISC (with the MIT notice of Feather, where it started), Noto Emoji is Apache-2.0, and the emoji names come from the Unicode emoji list (Unicode License v3). The licence texts and the exact sources are in [crates/fw-media/assets/stickers](crates/fw-media/assets/stickers/SOURCES.md).

## The project file

```json
{
  "settings": { "width": 1080, "height": 1920, "fps": 30 },
  "tracks": [
    { "id": "v1", "kind": "video", "clips": [
      { "id": "c1", "src": "talk.mp4", "start": 0, "duration": 4.2, "in": 1.5,
        "effects": [{ "plugin": "grade", "params": { "contrast": 1.1 } }] }
    ] },
    { "id": "v2", "kind": "video", "clips": [
      { "id": "c2", "start": 0.5, "duration": 3, "transform": { "y": -600 },
        "shape": { "kind": "ellipse", "width": 300, "height": 300, "fill": "none",
                   "stroke": "linear(#ff4d6d,#ffc762,0)", "stroke_width": 12,
                   "trim_end": [{ "t": 0, "v": 0, "ease": "easy_ease" }, { "t": 1, "v": 1 }] } }
    ] }
  ]
}
```

Times are in seconds. Media paths are relative to the project folder. Any field can be animated with keyframes. Later tracks are drawn on top. A `shape` clip is a vector shape: `kind` is `rect`, `ellipse`, `line`, `star`, `polygon` or `pie`, sizes are pixels before `transform.scale`, and its centre sits at `transform.x`/`y` (offsets from the middle of the canvas). `trim_start`, `trim_end` and `trim_offset` cut the outline like Trim Paths in After Effects: 0..1 along the path, starting at the top and going clockwise. Here the ring draws itself on in its first second. `framewave schema project` prints the full JSON Schema.

A clip's `transform` holds `x`, `y`, `scale`, `rotation`, `opacity` and `crop`, plus two camera controls that work on every layer:

- `anchor_x` / `anchor_y` (0..1 across the picture, default 0.5 = centre) is the point that scale and rotation turn around, so a zoom can push into a face instead of the middle.
- `shake` (a share of the frame width, 0.015 = a clean hit) shakes the layer with smooth noise, tuned by `shake_speed` (Hz) and `shake_rotation` (degrees). It is part of the transform, so motion blur smears it.

`punch clip.fw.json c1 --at 2,4.5 --point 0.3,0.4` keys zoom punches into a point; `shake clip.fw.json c1 --at 6` keys a short hit that settles back to still. Both take timeline times and can be undone.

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

Shaders can follow the music: `fw.beat` runs 0..1 from one `beat` (or `downbeat`) marker to the next and `fw.bar` from one `downbeat` to the next (both 0 without markers). `sample(fw_mirror(uv))` reads past the picture's edge as a mirror image instead of wrapping round. See [docs/plugins.md](docs/plugins.md).

## Layout

| Crate | What it does |
|---|---|
| `fw-core` | Project model, edit ops, undo, validation, keyframes |
| `fw-media` | FFmpeg decode/encode/probe, audio, proxies |
| `fw-plugins` | Plugin loading and shader checks (naga) |
| `fw-render` | GPU compositor, text, export |
| `fw-ai` | Silence, beats, transcript, captions, reframe, face tracks, looks |
| `fw-vision` | Face detection on the CPU (YuNet through tract), model download and checks |
| `framewave` | CLI and MCP server (also a library: the tool table) |
| `framewave-app` | Desktop app (Tauri 2): preview frame server, audio clock, file watcher |
| `app/` | Desktop app UI (Svelte 5 + Vite) |

## License

Dual-licensed under [MIT](LICENSE-MIT) or [Apache-2.0](LICENSE-APACHE), at your choice. Bundled fonts are under the SIL Open Font License (see `assets/fonts`).

The face model is not bundled: `framewave setup face` downloads it on request and saves its licence next to it. It is YuNet from the OpenCV Zoo, (c) 2020 Shiqi Yu, under MIT. It was trained on WIDER FACE (dataset licence CC BY-NC-ND 4.0); the weights are published under MIT. Details and checksum: [licences/yunet.md](licences/yunet.md).
