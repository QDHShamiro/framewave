---
name: framewave
description: Edit videos with the Framewave CLI or MCP server. Covers cutting, captions, vertical reframing, silence and filler removal, beat cuts, effects and rendering. Use when the user wants a video edited, cut, captioned, made vertical, synced to music or exported, and the framewave tools (or the `framewave` command) are available.
---

# Framewave

Framewave edits a video through a project file (`*.fw.json`). Every tool runs as an MCP tool (`framewave mcp`) or as a command (`framewave <tool> ...`).

## Loop

1. `framewave doctor` once. It shows whether ffmpeg, a GPU and whisper are available.
2. Make a project, or read one:
   - `framewave new edit.fw.json --media clip.mp4 [--preset vertical]`
   - `framewave info edit.fw.json`: short text, one line per clip. Read this instead of the JSON.
3. Edit, then look:
   - `framewave sheet edit.fw.json` gives one PNG of the whole edit.
   - `framewave frame edit.fw.json --at 3.2` gives one frame.
4. `framewave render edit.fw.json -o out.mp4`. Add `--scale 0.5` for a fast draft.

## Pick the right tool

| User wants | Tool |
|---|---|
| A TikTok/Reel/Short from a talking video | `social --music song.mp3 --look clean` |
| Remove pauses | `silence` (try `--dry-run` first) |
| Remove "um", "uh" or a sentence | `transcribe`, then `cut-words --fillers` / `--phrase "..."` |
| Captions | `transcribe`, then `captions` |
| Vertical / square version | `reframe --width 1080 --height 1920` (keeps faces in the crop after `setup face`) |
| Montage cut to music | `beatcut edit.fw.json --music song.mp3 --sources a.mp4 b.mp4 [--look full]` |
| Velocity / montage / cinematic edit | `look edit.fw.json --style velocity` (or `montage`, `cine`; needs music on the timeline) |
| Speed ramp on one clip | `ramp edit.fw.json c3 bullet` (montage, hero, flash_in, jump_cut, ...; `none` resets) |
| Fix a cut without moving others | `roll edit.fw.json c3 0.4` (cut later), `slip edit.fw.json c3 -1` (other footage) |
| Same look on many clips | `style edit.fw.json c1 c2 c3 c4` |
| J or L cut | `detach edit.fw.json c3`, then `trim` the new audio clip |
| Designed title, lower third, chart or card | `html edit.fw.json --code '<div class="card">…</div><style>…</style>' --at 1 --duration 3` (CSS animations play; check with `frame`) |
| Sound effect on a moment | `sfx edit.fw.json whoosh --at 2.4` (`sfx --list` shows the kinds; `beat` makes a demo song) |
| Music too loud under speech | `duck edit.fw.json` |
| Loudness for TikTok/Reels or YouTube | `render edit.fw.json --loudness -10.5` (YouTube: `-14`); `loudness out.mp4` checks it |
| Title or hook text | `text edit.fw.json "Wait for it" --at 0 --duration 2 --pop` |
| Shape: ring, line, badge, star or progress pie | `shape edit.fw.json ellipse --w 300 --fill none --stroke "#ffcc00" --draw 1` (rect, line, star, polygon, pie; keyframe `shape.trim_end` and friends) |
| Effect / transition | `plugins` to list them, then `effect <clip> <plugin> --param k=v` / `transition <clip> whip` |
| Many precise edits | `apply` with a JSON list of ops (`schema ops`) |
| A new effect | `plugin-new my_fx`, edit the shader, `plugin-check` |

## Rules

- Times are in seconds. Clip ids (`c1`, `c2`, ...) come from `info`.
- `cut`, `silence` and `cut-words` close the gap on every track, and the transcript follows.
- Wrong step? `undo`. History is kept on disk.
- Check with `sheet` before `render`. Rendering takes longer than looking.
- Read error messages. They name the fix (missing file, unknown clip id, which schema to read).
