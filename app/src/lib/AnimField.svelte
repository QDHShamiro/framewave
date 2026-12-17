<script lang="ts">
  // One animatable value: slider, ◆ keyframe toggle, jump to previous/next
  // key and the curve of the key under the playhead. Editing an animated
  // value writes a key at the playhead, like the stopwatch in After Effects.
  import { app, fps, run, seek } from "./state.svelte";
  import { EASES, animAt, animOf, keys } from "./anim";
  import CurveEditor from "./CurveEditor.svelte";
  import type { Clip } from "./types";

  let {
    clip,
    path,
    label,
    min,
    max,
    step = 0.01,
    fallback = 0,
    show = (v: number) => v.toFixed(2),
  }: {
    clip: Clip;
    path: string;
    label: string;
    min: number;
    max: number;
    step?: number;
    fallback?: number;
    show?: (v: number) => string;
  } = $props();

  const anim = $derived(animOf(clip, path));
  const ks = $derived(keys(anim));
  const local = $derived(Math.min(clip.duration, Math.max(0, app.t - clip.start)));
  const value = $derived(animAt(anim, local, fallback));
  const tol = $derived(0.5 / fps());
  const here = $derived(ks.find((k) => Math.abs(k.t - local) <= tol));
  const prev = $derived([...ks].reverse().find((k) => k.t < local - tol));
  const next = $derived(ks.find((k) => k.t > local + tol));

  const key = (t: number, v: number, ease?: string) => ({ op: "keyframe", clip: clip.id, path, t, v, ease: ease ?? "linear" });

  async function change(e: Event) {
    const v = parseFloat((e.currentTarget as HTMLInputElement).value);
    if (!Number.isFinite(v)) return;
    if (ks.length) await run("apply", { ops: [key(here?.t ?? local, v, here?.ease)] });
    else await run("set", { clip: clip.id, path, value: v });
  }

  async function toggle() {
    if (here) {
      await run("apply", { ops: [{ op: "remove_keyframe", clip: clip.id, path, t: here.t }] });
    } else if (ks.length) {
      await run("apply", { ops: [key(local, value)] });
    } else {
      // First key: the field becomes a one-key animation holding today's value.
      await run("set", { clip: clip.id, path, value: [{ t: local, v: value }] });
    }
  }

  async function setEase(ease: string) {
    if (here) await run("apply", { ops: [key(here.t, here.v, ease)] });
  }

  const named = (e?: string) => (EASES as readonly string[]).includes(e ?? "linear");
</script>

<div class="field" data-path={path}>
  <span class="label">{label}</span>
  <input type="range" {min} {max} {step} {value} onchange={change} aria-label={label} />
  <span class="val">{show(value)}</span>
  <div class="keys">
    <button class="nav" disabled={!prev} onclick={() => prev && seek(clip.start + prev.t)} title="Previous keyframe" aria-label="Previous keyframe">◀</button>
    <button class="dia" class:on={!!here} class:anim={ks.length > 0} onclick={toggle} title={here ? "Remove keyframe" : "Add keyframe at the playhead"} aria-label="Keyframe">◆</button>
    <button class="nav" disabled={!next} onclick={() => next && seek(clip.start + next.t)} title="Next keyframe" aria-label="Next keyframe">▶</button>
  </div>
  {#if here}
    <select class="ease" value={here.ease ?? "linear"} onchange={(e) => setEase(e.currentTarget.value)} title="Curve to the next keyframe">
      {#if !named(here.ease)}<option value={here.ease}>custom curve</option>{/if}
      {#each EASES as e (e)}<option value={e}>{e.replace("_", " ")}</option>{/each}
    </select>
    {#if next}<CurveEditor value={here.ease} onchange={setEase} />{/if}
  {/if}
</div>

<style>
  .field {
    display: grid;
    grid-template-columns: 62px 1fr 44px auto;
    align-items: center;
    gap: 4px 6px;
    font-size: 12px;
    color: var(--text-dim);
  }
  .val {
    font: 11px var(--mono);
    text-align: right;
    color: var(--text);
  }
  .keys {
    display: flex;
  }
  .keys button {
    background: none;
    border: 0;
    padding: 0 2px;
    font-size: 12px;
    color: var(--text-dim);
    cursor: pointer;
  }
  .keys button:disabled {
    opacity: 0.25;
    cursor: default;
  }
  .dia {
    font-size: 14px !important;
  }
  .dia.anim {
    color: var(--text) !important;
  }
  .dia.on {
    color: var(--accent, #f5b942) !important;
  }
  .ease {
    grid-column: 2 / -1;
    font-size: 11px;
  }
</style>
