# Examples

Each recipe runs as shown from a folder that has the media files in it.

## Talking video → TikTok / Reel / Short

```sh
framewave new short.fw.json --media talk.mp4
framewave social short.fw.json --music song.mp3 --look clean --language en
framewave sheet short.fw.json        # check
framewave render short.fw.json -o short.mp4
```

## Edit by text

```sh
framewave transcribe talk.fw.json --language en   # numbered words
framewave cut-words talk.fw.json --phrase "and this part is boring" --dry-run
framewave cut-words talk.fw.json --phrase "and this part is boring"
framewave cut-words talk.fw.json --fillers         # um, uh, äh, stutters
framewave captions talk.fw.json
```

## Montage cut to the beat

```sh
framewave new mv.fw.json --preset vertical
framewave beatcut mv.fw.json --music song.mp3 --sources a.mp4 b.mp4 c.mp4 --every 2 --look full
framewave render mv.fw.json -o mv.mp4
```

## Many edits in one step

[`punch-in.json`](punch-in.json) splits clip `c1` at 2 s and zooms into the second part. It also adds a grade, a whip transition and a marker. It is one undo step:

```sh
framewave apply edit.fw.json @punch-in.json
```

## Your own effect

```sh
framewave plugin-new vhs --dir plugins     # inside the project folder
# edit plugins/vhs/shader.wgsl
framewave plugin-check plugins/vhs
framewave effect edit.fw.json c1 vhs
framewave frame edit.fw.json --at 1
```
