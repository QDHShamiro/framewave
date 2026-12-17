<script lang="ts">
  import { app, duration, fps, run, seek } from "./state.svelte";
  import { convertFileSrc } from "@tauri-apps/api/core";
  import { clipKind, clipLabel, num, type Clip, type Track } from "./types";
  import { wave } from "./wave";
  import { clipKeyTimes } from "./anim";

  const HEAD = 72; // track header width
  const RULER = 26;
  const ROW = 54;
  const EDGE = 7; // trim handle width in px
  const SNAP = 8; // snap distance in px

  const thumbBase = convertFileSrc("thumb", "fwthumb");
  const THUMB_H = 64;

  let scroller: HTMLDivElement | undefined = $state();
  let viewW = $state(800);

  /** Video tracks top-down (highest layer first), then audio tracks. */
  const rows = $derived.by(() => {
    const tracks = app.view?.project.tracks ?? [];
    return [...tracks.filter((t) => t.kind === "video").reverse(), ...tracks.filter((t) => t.kind === "audio")];
  });
  const end = $derived(Math.max(duration(), app.t) + 10);
  const width = $derived(Math.max(viewW - HEAD, end * app.pps));

  /** Ruler step: the smallest "nice" step at least 70 px wide. */
  const ticks = $derived.by(() => {
    const steps = [1 / fps(), 0.1, 0.25, 0.5, 1, 2, 5, 10, 15, 30, 60, 120, 300, 600];
    const step = steps.find((s) => s * app.pps >= 70) ?? 600;
    const out: { t: number; label: string }[] = [];
    for (let t = 0; t <= end; t += step) out.push({ t, label: label(t, step) });
    return { step, out };
  });

  function label(t: number, step: number): string {
    const m = Math.floor(t / 60);
    const s = t % 60;
    if (step < 1) return `${m}:${s.toFixed(step < 0.1 ? 2 : 1).padStart(step < 0.1 ? 5 : 4, "0")}`;
    return `${m}:${String(Math.round(s)).padStart(2, "0")}`;
  }

  /** Thumbnail strip of a video clip: one picture per tile, from its source. */
  function thumbs(clip: Clip): { url: string; w: number }[] {
    if (!clip.src || clipKind(clip) !== "media") return [];
    const s = app.view!.project.settings;
    const tileW = Math.round((ROW - 8) * Math.min(16 / 9, Math.max(9 / 16, s.width / s.height)));
    const px = clip.duration * app.pps;
    const n = Math.min(60, Math.ceil(px / tileW));
    const speed = num(clip.speed, 1);
    const out = [];
    for (let i = 0; i < n; i++) {
      const t = Math.round(((clip.in ?? 0) + ((i * tileW) / app.pps) * speed) * 4) / 4;
      out.push({ url: `${thumbBase}?src=${encodeURIComponent(clip.src)}&t=${t}&h=${THUMB_H}`, w: tileW });
    }
    return out;
  }

  // --- dragging ----------------------------------------------------------------

  type Mode = "move" | "start" | "end";
  let drag = $state<{
    id: string;
    mode: Mode;
    x0: number;
    start: number;
    dur: number;
    track: string;
    target: string;
    /** New start / end while dragging (seconds). */
    nextStart: number;
    nextEnd: number;
    moved: boolean;
    snapAt: number | null;
  } | null>(null);

  function edges(except: string): number[] {
    const out = [0, app.t];
    for (const tr of app.view?.project.tracks ?? [])
      for (const c of tr.clips) if (c.id !== except) out.push(c.start, c.start + c.duration);
    for (const m of app.view?.project.markers ?? []) out.push(m.t);
    return out;
  }

  /** Nearest edge within SNAP px of any of `points`: returns the shift to apply. */
  function snap(points: number[], except: string): { shift: number; at: number | null } {
    let best = { shift: 0, at: null as number | null, dist: SNAP / app.pps };
    for (const e of edges(except))
      for (const p of points) {
        const d = Math.abs(e - p);
        if (d < best.dist) best = { shift: e - p, at: e, dist: d };
      }
    return { shift: best.shift, at: best.at };
  }

  function onClipDown(ev: PointerEvent, clip: Clip, track: Track) {
    if (ev.button !== 0) return;
    ev.stopPropagation();
    const el = ev.currentTarget as HTMLElement;
    const r = el.getBoundingClientRect();
    const x = ev.clientX - r.left;
    const mode: Mode = r.width > EDGE * 3 && x < EDGE ? "start" : r.width > EDGE * 3 && x > r.width - EDGE ? "end" : "move";
    if (ev.shiftKey || ev.ctrlKey || ev.metaKey) {
      app.selected = app.selected.includes(clip.id) ? app.selected.filter((s) => s !== clip.id) : [...app.selected, clip.id];
    } else if (!app.selected.includes(clip.id)) {
      app.selected = [clip.id];
    }
    drag = {
      id: clip.id,
      mode,
      x0: ev.clientX,
      start: clip.start,
      dur: clip.duration,
      track: track.id,
      target: track.id,
      nextStart: clip.start,
      nextEnd: clip.start + clip.duration,
      moved: false,
      snapAt: null,
    };
    el.setPointerCapture(ev.pointerId);
  }

  function onClipMove(ev: PointerEvent) {
    if (!drag) return;
    const dx = ev.clientX - drag.x0;
    if (!drag.moved && Math.abs(dx) < 3 && drag.mode !== "move") return;
    if (!drag.moved && Math.abs(dx) < 3) {
      // A move can also change the track without moving in time.
      const row = rowAt(ev.clientX, ev.clientY);
      if (!row || row === drag.track) return;
    }
    drag.moved = true;
    const dt = dx / app.pps;
    const minLen = 1 / fps();
    if (drag.mode === "move") {
      let s = Math.max(0, drag.start + dt);
      const sn = snap([s, s + drag.dur], drag.id);
      s = Math.max(0, s + sn.shift);
      drag.nextStart = s;
      drag.nextEnd = s + drag.dur;
      drag.snapAt = sn.at;
      const row = rowAt(ev.clientX, ev.clientY);
      const kind = rows.find((r) => r.id === drag!.track)?.kind;
      if (row && rows.find((r) => r.id === row)?.kind === kind) drag.target = row;
    } else if (drag.mode === "start") {
      let s = Math.max(0, drag.start + dt);
      const sn = snap([s], drag.id);
      s = Math.min(drag.start + drag.dur - minLen, Math.max(0, s + sn.shift));
      drag.nextStart = s;
      drag.snapAt = sn.at;
    } else {
      let e = drag.start + drag.dur + dt;
      const sn = snap([e], drag.id);
      e = Math.max(drag.start + minLen, e + sn.shift);
      drag.nextEnd = e;
      drag.snapAt = sn.at;
    }
  }

  async function onClipUp() {
    const d = drag;
    drag = null;
    if (!d || !d.moved) return;
    const r = (v: number) => Math.round(v * 1e4) / 1e4;
    if (d.mode === "move") {
      if (Math.abs(d.nextStart - d.start) < 1e-6 && d.target === d.track) return;
      await run("move", { clip: d.id, to: r(d.nextStart), track: d.target !== d.track ? d.target : null });
    } else if (d.mode === "start") {
      await run("trim", { clip: d.id, start: r(d.nextStart) });
    } else {
      await run("trim", { clip: d.id, end: r(d.nextEnd) });
    }
  }

  function rowAt(x: number, y: number): string | null {
    const el = document.elementFromPoint(x, y)?.closest<HTMLElement>("[data-track]");
    return el?.dataset.track ?? null;
  }

  function geometry(clip: Clip, track: Track) {
    if (drag && drag.id === clip.id) {
      return { left: drag.nextStart, len: drag.nextEnd - drag.nextStart, row: drag.target };
    }
    return { left: clip.start, len: clip.duration, row: track.id };
  }

  // --- scrubbing and zoom --------------------------------------------------------

  let scrubbing = false;
  function timeAt(ev: PointerEvent): number {
    const r = scroller!.getBoundingClientRect();
    return (ev.clientX - r.left - HEAD + scroller!.scrollLeft) / app.pps;
  }
  function onScrubDown(ev: PointerEvent) {
    if (ev.button !== 0 || !app.view) return;
    scrubbing = true;
    (ev.currentTarget as HTMLElement).setPointerCapture(ev.pointerId);
    void seek(timeAt(ev));
  }
  function onScrubMove(ev: PointerEvent) {
    if (scrubbing) void seek(timeAt(ev));
  }
  function onTrackDown(ev: PointerEvent) {
    if (ev.button !== 0) return;
    app.selected = [];
    onScrubDown(ev);
  }

  function onWheel(ev: WheelEvent) {
    if (!scroller) return;
    if (ev.ctrlKey || ev.metaKey) {
      ev.preventDefault();
      const r = scroller.getBoundingClientRect();
      const x = ev.clientX - r.left - HEAD;
      const t = (x + scroller.scrollLeft) / app.pps;
      app.pps = Math.min(1500, Math.max(4, app.pps * Math.exp(-ev.deltaY * 0.0015)));
      scroller.scrollLeft = t * app.pps - x;
    } else if (!ev.shiftKey && Math.abs(ev.deltaY) > Math.abs(ev.deltaX)) {
      // Plain wheel scrolls in time; Shift+wheel or a trackpad scrolls rows.
      ev.preventDefault();
      scroller.scrollLeft += ev.deltaY;
    }
  }

  /** Keeps the playhead in view while playing. */
  $effect(() => {
    const x = app.t * app.pps;
    if (!scroller || !app.playing) return;
    const visible = scroller.clientWidth - HEAD;
    if (x < scroller.scrollLeft || x > scroller.scrollLeft + visible - 40) scroller.scrollLeft = x - visible * 0.2;
  });

  export function zoom(factor: number) {
    app.pps = Math.min(1500, Math.max(4, app.pps * factor));
  }
  export function fit() {
    if (!scroller) return;
    app.pps = Math.min(1500, Math.max(4, (scroller.clientWidth - HEAD - 40) / Math.max(1, duration())));
    scroller.scrollLeft = 0;
  }
</script>

<section class="timeline" bind:clientWidth={viewW}>
  <div class="scroller" bind:this={scroller} onwheel={onWheel}>
    <div class="content" style:width="{width + HEAD}px" style:--head="{HEAD}px">
      <!-- ruler -->
      <div
        class="ruler"
        style:height="{RULER}px"
        role="slider"
        tabindex="-1"
        aria-label="Playhead"
        aria-valuenow={app.t}
        onpointerdown={onScrubDown}
        onpointermove={onScrubMove}
        onpointerup={() => (scrubbing = false)}
      >
        <div class="corner"></div>
        {#each ticks.out as tk (tk.t)}
          <div class="tick" style:left="{HEAD + tk.t * app.pps}px"><span>{tk.label}</span></div>
        {/each}
        {#each app.view?.project.markers ?? [] as m, i (i)}
          <div class="marker" style:left="{HEAD + m.t * app.pps}px" title={m.label ?? ""}></div>
        {/each}
      </div>

      <!-- tracks -->
      {#each rows as track (track.id)}
        <div class="row" class:audio={track.kind === "audio"} data-track={track.id} style:height="{ROW}px">
          <div class="head" title={track.name ?? track.id}>
            <span class="tid">{track.id.toUpperCase()}</span>
            {#if track.muted}<span class="flag">muted</span>{/if}
            {#if track.hidden}<span class="flag">hidden</span>{/if}
          </div>
          <div class="lane" role="presentation" onpointerdown={onTrackDown} onpointermove={onScrubMove} onpointerup={() => (scrubbing = false)}></div>
        </div>
      {/each}

      <!-- clips are drawn over the rows so they can move between tracks -->
      {#each rows as track (track.id)}
        {#each track.clips as clip (clip.id)}
          {@const g = geometry(clip, track)}
          {@const rowIndex = rows.findIndex((r) => r.id === g.row)}
          <div
            class="clip {clipKind(clip)}"
            class:audio={track.kind === "audio"}
            class:selected={app.selected.includes(clip.id)}
            class:dragging={drag?.id === clip.id && drag.moved}
            style:left="{HEAD + g.left * app.pps}px"
            style:width="{Math.max(2, g.len * app.pps)}px"
            style:top="{RULER + rowIndex * ROW + 4}px"
            style:height="{ROW - 8}px"
            role="button"
            tabindex="-1"
            data-clip={clip.id}
            title="{clip.id} · {clipLabel(clip)} · {clip.start.toFixed(2)}s → {(clip.start + clip.duration).toFixed(2)}s"
            onpointerdown={(e) => onClipDown(e, clip, track)}
            onpointermove={onClipMove}
            onpointerup={onClipUp}
            onpointercancel={() => (drag = null)}
          >
            {#if track.kind === "video"}
              <div class="strip">
                {#each thumbs(clip) as th, i (i)}<img src={th.url} alt="" loading="lazy" draggable="false" style:width="{th.w}px" onerror={(e) => ((e.currentTarget as HTMLImageElement).style.visibility = "hidden")} />{/each}
              </div>
            {:else if clip.src}
              <canvas class="wave" use:wave={{ src: clip.src, from: clip.in ?? 0, speed: num(clip.speed, 1), duration: clip.duration, pps: app.pps, color: "rgb(255 255 255 / 0.45)" }}></canvas>
            {/if}
            {#if clip.transition}<div class="trans" style:width="{(clip.transition.duration / 2) * app.pps}px"></div>{/if}
            <span class="name">{clipLabel(clip)}</span>
            {#if clip.effects?.length}<span class="fx">fx {clip.effects.length}</span>{/if}
            {#if app.selected.includes(clip.id)}
              {#each clipKeyTimes(clip) as kt (kt)}
                <button class="kf" style:left="{kt * app.pps}px" title="Keyframe at {kt.toFixed(2)}s" aria-label="Keyframe" onpointerdown={(e) => { e.stopPropagation(); void seek(clip.start + kt); }}>◆</button>
              {/each}
            {/if}
            <div class="edge l"></div>
            <div class="edge r"></div>
          </div>
        {/each}
      {/each}

      {#if drag?.snapAt != null}
        <div class="snapline" style:left="{HEAD + drag.snapAt * app.pps}px"></div>
      {/if}
      <div class="playhead" style:left="{HEAD + app.t * app.pps}px"></div>
    </div>
  </div>
</section>

<style>
  .timeline {
    min-height: 0;
    min-width: 0;
    display: flex;
    flex-direction: column;
    border-top: 1px solid var(--line);
    background: var(--bg);
    user-select: none;
  }
  .scroller {
    flex: 1;
    overflow: auto;
    position: relative;
  }
  .content {
    position: relative;
    min-height: 100%;
  }
  .ruler {
    position: sticky;
    top: 0;
    z-index: 4;
    background: var(--bg-raised);
    border-bottom: 1px solid var(--line);
    cursor: text;
  }
  .corner {
    position: sticky;
    left: 0;
    width: var(--head);
    height: 100%;
    background: var(--bg-raised);
    z-index: 2;
    border-right: 1px solid var(--line);
  }
  .tick {
    position: absolute;
    top: 0;
    bottom: 0;
    border-left: 1px solid var(--line-strong);
    pointer-events: none;
  }
  .tick span {
    position: absolute;
    left: 4px;
    top: 5px;
    font: 11px var(--mono);
    color: var(--text-dim);
    white-space: nowrap;
  }
  .marker {
    position: absolute;
    bottom: 0;
    width: 8px;
    height: 8px;
    margin-left: -4px;
    background: var(--marker);
    clip-path: polygon(50% 100%, 0 0, 100% 0);
  }
  .row {
    display: flex;
    border-bottom: 1px solid var(--line);
  }
  .row.audio .lane {
    background: var(--lane-audio);
  }
  .head {
    position: sticky;
    left: 0;
    z-index: 3;
    width: var(--head);
    flex: none;
    display: flex;
    flex-direction: column;
    justify-content: center;
    gap: 2px;
    padding-left: 12px;
    background: var(--bg-raised);
    border-right: 1px solid var(--line);
  }
  .tid {
    font: 600 11px var(--mono);
    color: var(--text-dim);
    letter-spacing: 0.04em;
  }
  .flag {
    font-size: 11px;
    color: var(--warn);
  }
  .lane {
    flex: 1;
    background: var(--lane);
  }
  .clip {
    position: absolute;
    z-index: 1;
    border-radius: 5px;
    background: var(--clip-video);
    border: 1px solid rgb(255 255 255 / 0.08);
    overflow: hidden;
    display: flex;
    align-items: flex-start;
    gap: 6px;
    padding: 5px 9px;
    cursor: grab;
    color: #e9edf5;
    font-size: 11.5px;
  }
  .clip.audio {
    background: var(--clip-audio);
  }
  .clip.text {
    background: var(--clip-text);
  }
  .clip.shape {
    background: var(--clip-shape);
  }
  .clip.color {
    background: var(--clip-color);
  }
  .clip.adjust {
    background: var(--clip-adjust);
  }
  .kf {
    position: absolute;
    bottom: 1px;
    transform: translateX(-50%);
    background: none;
    border: 0;
    padding: 0;
    font-size: 12px;
    line-height: 1;
    color: var(--accent);
    text-shadow: 0 0 2px #000;
    cursor: pointer;
    z-index: 2;
  }
  .clip.selected {
    border-color: var(--accent);
    box-shadow: inset 0 0 0 1px var(--accent);
  }
  .clip.dragging {
    opacity: 0.85;
    z-index: 5;
    cursor: grabbing;
  }
  .strip {
    position: absolute;
    inset: 0;
    display: flex;
    overflow: hidden;
    opacity: 0.55;
    pointer-events: none;
  }
  .wave {
    position: absolute;
    left: 0;
    top: 0;
    width: 100%;
    height: 100%;
    pointer-events: none;
  }
  .strip img {
    height: 100%;
    flex: none;
    object-fit: cover;
  }
  .name,
  .fx {
    position: relative;
    text-shadow: 0 1px 2px rgb(0 0 0 / 0.8);
  }
  .name {
    white-space: nowrap;
    overflow: hidden;
    text-overflow: ellipsis;
    pointer-events: none;
  }
  .fx {
    font: 11px var(--mono);
    opacity: 0.7;
    pointer-events: none;
  }
  .trans {
    position: absolute;
    left: 0;
    top: 0;
    bottom: 0;
    background: linear-gradient(90deg, rgb(255 255 255 / 0.25), transparent);
    pointer-events: none;
  }
  .edge {
    position: absolute;
    top: 0;
    bottom: 0;
    width: 7px;
    cursor: ew-resize;
  }
  .edge.l {
    left: 0;
  }
  .edge.r {
    right: 0;
  }
  .clip:hover .edge {
    background: rgb(255 255 255 / 0.12);
  }
  .playhead {
    position: absolute;
    top: 0;
    bottom: 0;
    width: 1px;
    background: var(--accent);
    z-index: 6;
    pointer-events: none;
  }
  .playhead::before {
    content: "";
    position: absolute;
    top: 0;
    left: -5px;
    border: 5px solid transparent;
    border-top: 7px solid var(--accent);
  }
  .snapline {
    position: absolute;
    top: 0;
    bottom: 0;
    width: 1px;
    background: var(--snap);
    z-index: 6;
    pointer-events: none;
  }
</style>
