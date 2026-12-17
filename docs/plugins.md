# Writing plugins

An effect or transition is a folder with two files:

```
my_effect/
  plugin.toml    # name, kind, parameters
  shader.wgsl    # one WGSL function
```

Framewave looks for plugin folders in these places, in this order. A later plugin with the same id replaces an earlier one:

1. Built-ins (`plugins/` in this repo, compiled in)
2. `~/.framewave/plugins/`
3. Every folder in `FRAMEWAVE_PLUGINS` (a path list)
4. `<project folder>/plugins/`

You don't need to rebuild anything. Save the files and the next `frame`, `sheet` or `render` picks them up.

## Quick start

```sh
framewave plugin-new my_effect                  # effect template
framewave plugin-new my_wipe --kind transition  # transition template
framewave plugin-check ~/.framewave/plugins/my_effect
framewave effect clip.fw.json c1 my_effect --param amount=0.7
framewave frame clip.fw.json --at 1             # look at it
```

`plugin-check` compiles the shader with naga (the compiler inside wgpu). Errors come back with line numbers in your file.

## plugin.toml

```toml
id = "grade"                 # a-z, 0-9, _ ; must match how clips refer to it
name = "Color grade"
kind = "effect"              # or "transition"
description = "Exposure, contrast, saturation, warmth and vignette in one pass."
tags = ["color"]             # optional

[[param]]
id = "contrast"              # read in the shader as p_contrast()
label = "Contrast"
default = 1.0
min = 0.0                    # optional, values are clamped
max = 3.0
```

A plugin can have up to 16 parameters. Every parameter can be animated with keyframes (`keyframe <clip> effects.0.contrast ...`).

## shader.wgsl

An **effect** defines:

```wgsl
fn effect(uv: vec2<f32>) -> vec4<f32> {
    let c = sample(uv);
    return vec4<f32>(vec3<f32>(luma(c.rgb)) * p_amount(), c.a);
}
```

A **transition** defines:

```wgsl
fn transition(uv: vec2<f32>, progress: f32) -> vec4<f32> {
    return mix(sample_a(uv), sample_b(uv), smoothstep(0.0, 1.0, progress));
}
```

`uv` runs from (0, 0) at the top left to (1, 1) at the bottom right. Colors are **premultiplied** RGBA from 0 to 1. Keep `rgb ≤ a`.

What you can use:

| Name | What |
|---|---|
| `sample(uv)` | The clip's picture (effects) |
| `sample_a(uv)`, `sample_b(uv)` | Outgoing and incoming clip (transitions) |
| `p_<param>()` | Current value of a parameter |
| `fw.size` | Output size in pixels |
| `px()` | Size of one pixel in uv units |
| `fw.time` | Seconds since the clip or transition started |
| `fw.progress` | 0 to 1 through the clip or transition |
| `fw.duration` | Length in seconds |
| `fw.seed` | A random number per clip that stays the same across frames |
| `fw.beat` | 0 to 1 from one beat marker to the next (markers labelled `beat` or `downbeat`), 0 before the first and after the last. `1.0 - fw.beat` is a pulse that hits on every beat |
| `fw.bar` | 0 to 1 from one `downbeat` marker to the next, 0 without downbeats |
| `fw_mirror(uv)` | Folds a uv that left 0 to 1 back in like a mirror. `sample(fw_mirror(uv + offset))` moves the picture without wrapped or smeared edges |
| `luma(rgb)` | Brightness |
| `hash11(x)`, `hash21(p)`, `noise11(x)` | Random numbers and smooth noise |

The 18 built-ins in [`plugins/`](../plugins) are short, working examples. Look at `grade`, `glitch`, `shake`, `whip` and `wipe`.

## Sharing

A plugin is just a folder, so you can share it as a git repo or a zip. Please send good general-purpose ones as a PR to `plugins/`.
