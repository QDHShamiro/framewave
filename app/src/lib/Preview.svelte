<script lang="ts">
  import { frameUrl } from "./api";
  import { app, duration, fps, tick, toggle, seek } from "./state.svelte";
  import { timecode } from "./types";

  let canvas: HTMLCanvasElement | undefined = $state();
  let box: HTMLDivElement | undefined = $state();
  let boxW = $state(0);
  let boxH = $state(0);

  const aspect = $derived(app.view ? app.view.project.settings.width / app.view.project.settings.height : 16 / 9);
  const size = $derived.by(() => {
    const w = Math.min(boxW, boxH * aspect);
    return { w: Math.max(1, Math.floor(w)), h: Math.max(1, Math.floor(w / aspect)) };
  });

  // One frame request at a time; while it runs only the newest wish is kept.
  let busy = false;
  let wanted: { t: number; v: number } | null = null;
  let shown = { t: -1, v: -1 };
  let fpsShown = $state(0);
  let frames = 0;
  let since = performance.now();

  async function draw(t: number, v: number) {
    if (busy) {
      wanted = { t, v };
      return;
    }
    busy = true;
    try {
      const res = await fetch(`${frameUrl}?t=${t.toFixed(4)}&v=${v}`, { cache: "no-store" });
      if (res.status === 200 && canvas) {
        const bmp = await createImageBitmap(await res.blob());
        if (canvas.width !== bmp.width || canvas.height !== bmp.height) {
          canvas.width = bmp.width;
          canvas.height = bmp.height;
        }
        canvas.getContext("2d")?.drawImage(bmp, 0, 0);
        bmp.close();
        shown = { t, v };
        frames++;
      } else if (res.status >= 400) {
        app.error = await res.text();
      }
    } catch (e) {
      app.error = String(e);
    } finally {
      busy = false;
      const next = wanted;
      wanted = null;
      if (next && (next.t !== shown.t || next.v !== shown.v)) void draw(next.t, next.v);
    }
  }

  // Redraw when the playhead or the project changes.
  $effect(() => {
    const t = app.t;
    const v = app.version;
    if (app.view) void draw(t, v);
  });

  // Playback loop: the audio clock drives the playhead.
  $effect(() => {
    if (!app.playing) return;
    let alive = true;
    let pending = false;
    const loop = () => {
      if (!alive) return;
      if (!pending) {
        pending = true;
        tick().finally(() => (pending = false));
      }
      const now = performance.now();
      if (now - since > 1000) {
        fpsShown = Math.round((frames * 1000) / (now - since));
        frames = 0;
        since = now;
      }
      requestAnimationFrame(loop);
    };
    frames = 0;
    since = performance.now();
    requestAnimationFrame(loop);
    return () => {
      alive = false;
      fpsShown = 0;
    };
  });
</script>

<section class="preview">
  <div class="stage" bind:this={box} bind:clientWidth={boxW} bind:clientHeight={boxH}>
    {#if app.view}
      <canvas bind:this={canvas} style:width="{size.w}px" style:height="{size.h}px"></canvas>
    {:else}
      <div class="empty">
        <p class="big">Drop a video here</p>
        <p>or open a project with <kbd>Ctrl</kbd> + <kbd>O</kbd></p>
      </div>
    {/if}
  </div>
  <div class="transport">
    <button class="icon" title="Back to start (Home)" onclick={() => seek(0)} disabled={!app.view} aria-label="Back to start">
      <svg viewBox="0 0 16 16"><path d="M3 3h2v10H3zM13 3v10L6 8z" /></svg>
    </button>
    <button class="icon play" title="Play / pause (Space)" onclick={toggle} disabled={!app.view} aria-label="Play or pause">
      {#if app.playing}
        <svg viewBox="0 0 16 16"><path d="M4 3h3v10H4zM9 3h3v10H9z" /></svg>
      {:else}
        <svg viewBox="0 0 16 16"><path d="M4 2.5v11L13 8z" /></svg>
      {/if}
    </button>
    <span class="tc">{timecode(app.t, fps())}</span>
    <span class="dim">/ {timecode(duration(), fps())}</span>
    <span class="spacer"></span>
    {#if app.playing && fpsShown}<span class="dim">{fpsShown} fps</span>{/if}
    {#if app.view}
      <span class="dim">{app.view.project.settings.width}×{app.view.project.settings.height} · {fps()} fps</span>
    {/if}
  </div>
</section>

<style>
  .preview {
    display: flex;
    flex-direction: column;
    min-height: 0;
    min-width: 0;
  }
  .stage {
    flex: 1;
    min-height: 0;
    display: grid;
    place-items: center;
    background: var(--bg-deep);
    overflow: hidden;
  }
  canvas {
    display: block;
    background: #000;
    box-shadow: 0 0 0 1px var(--line);
  }
  .empty {
    text-align: center;
    color: var(--text-dim);
  }
  .empty .big {
    font-size: 18px;
    color: var(--text);
    margin-bottom: 6px;
  }
  .transport {
    display: flex;
    align-items: center;
    gap: 8px;
    padding: 6px 12px;
    border-top: 1px solid var(--line);
    font-variant-numeric: tabular-nums;
  }
  .tc {
    font-family: var(--mono);
    font-size: 13px;
  }
  .dim {
    color: var(--text-dim);
    font-family: var(--mono);
    font-size: 12px;
  }
  .spacer {
    flex: 1;
  }
  .play {
    width: 34px;
    height: 34px;
    border-radius: 50%;
    background: var(--accent);
    color: #111;
  }
  .play:hover:not(:disabled) {
    background: var(--accent-hi);
  }
</style>
