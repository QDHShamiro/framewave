<script lang="ts">
  import { onMount } from "svelte";
  import { listen } from "@tauri-apps/api/event";
  import { getCurrentWebview } from "@tauri-apps/api/webview";
  import { api } from "./lib/api";
  import Inspector from "./lib/Inspector.svelte";
  import Preview from "./lib/Preview.svelte";
  import Timeline from "./lib/Timeline.svelte";
  import { addMedia, app, exportVideo, fps, open, redo, reload, remove, run, seek, split, toggle, undo } from "./lib/state.svelte";

  let timeline: Timeline | undefined = $state();
  let aiOpen = $state(false);
  let timelineH = $state(300);

  const ai = [
    { label: "Remove silence", hint: "Cuts out pauses", go: () => run("silence", {}, "Removing silence…") },
    {
      label: "Captions",
      hint: "Speech to animated captions (needs Whisper)",
      go: async () => {
        if ((await run("transcribe", {}, "Transcribing…")) !== null) await run("captions", {}, "Adding captions…");
      },
    },
    { label: "Vertical 9:16", hint: "Reframes for TikTok, Shorts, Reels", go: () => run("reframe", {}, "Reframing…") },
    { label: "Social edit", hint: "Vertical + no pauses + captions + look", go: () => run("social", {}, "Making a social edit…") },
    { label: "Clean look", hint: "Beat cuts, zoom punches, soft grade", go: () => run("look", { style: "clean" }, "Styling…") },
    { label: "Velocity edit", hint: "Cut every 2 beats, each piece shoots in fast", go: () => run("look", { style: "velocity" }, "Styling…") },
    { label: "Montage look", hint: "Punch on every beat, whip cuts, speed curves", go: () => run("look", { style: "montage" }, "Styling…") },
    { label: "Cinematic look", hint: "Hard cuts, dark contrast grade, grain", go: () => run("look", { style: "cine" }, "Styling…") },
  ];

  function typing(e: KeyboardEvent): boolean {
    const t = e.target as HTMLElement | null;
    return !!t && (t.tagName === "INPUT" || t.tagName === "TEXTAREA" || t.tagName === "SELECT" || t.isContentEditable);
  }

  function onKey(e: KeyboardEvent) {
    if (typing(e)) return;
    const mod = e.ctrlKey || e.metaKey;
    const k = e.key.toLowerCase();
    const step = e.shiftKey ? 1 : 1 / fps();
    const actions: Record<string, () => unknown> = {
      " ": toggle,
      s: split,
      delete: () => remove(e.shiftKey),
      backspace: () => remove(e.shiftKey),
      arrowleft: () => seek(app.t - step),
      arrowright: () => seek(app.t + step),
      home: () => seek(0),
      end: () => seek(app.view?.duration ?? 0),
      "+": () => timeline?.zoom(1.25),
      "=": () => timeline?.zoom(1.25),
      "-": () => timeline?.zoom(0.8),
      "0": () => timeline?.fit(),
      escape: () => (app.selected = []),
    };
    const withMod: Record<string, () => unknown> = {
      z: () => (e.shiftKey ? redo() : undo()),
      y: redo,
      o: () => open(),
      e: exportVideo,
      i: () => addMedia(),
    };
    const action = mod ? withMod[k] : actions[k];
    if (!action) return;
    e.preventDefault();
    void action();
  }

  // Timeline height drag handle.
  let resizing = false;
  function onSplitDown(e: PointerEvent) {
    resizing = true;
    (e.currentTarget as HTMLElement).setPointerCapture(e.pointerId);
  }
  function onSplitMove(e: PointerEvent) {
    if (resizing) timelineH = Math.min(window.innerHeight - 260, Math.max(140, window.innerHeight - e.clientY));
  }

  onMount(() => {
    let reloadTimer: ReturnType<typeof setTimeout> | undefined;
    const unlisten = [
      // Edits from an AI agent or the CLI while the app is open.
      listen("project-changed", () => {
        clearTimeout(reloadTimer);
        reloadTimer = setTimeout(reload, 120);
      }),
      getCurrentWebview().onDragDropEvent((e) => {
        if (e.payload.type !== "drop" || !e.payload.paths.length) return;
        const paths = [...e.payload.paths];
        if (paths[0].endsWith(".json")) void open(paths[0]);
        else void addMedia(paths);
      }),
    ];
    api.startPath().then((p) => {
      if (p) void open(p);
    });
    api.ffmpegOk().then((ok) => {
      if (!ok)
        app.error =
          "FFmpeg not found. Install it (Windows: winget install Gyan.FFmpeg) or put ffmpeg next to Framewave, then restart.";
    });
    return () => unlisten.forEach((u) => u.then((f) => f()));
  });
</script>

<svelte:window onkeydown={onKey} onclick={() => (aiOpen = false)} />

<div class="shell" style:--tl="{timelineH}px">
  <header class="bar">
    <div class="brand">
      <svg viewBox="0 0 24 24" aria-hidden="true"><path d="M2 15c3 0 3-6 6-6s3 6 6 6 3-6 6-6 2 3 2 3" /></svg>
      Framewave
    </div>
    <span class="file">{app.view?.name ?? ""}</span>
    <div class="group">
      <button onclick={() => open()} title="Open project or video (Ctrl+O)">Open</button>
      <button onclick={() => addMedia()} title="Add media (Ctrl+I)">Add media</button>
    </div>
    <div class="group">
      <button class="icon" onclick={undo} disabled={!app.view} title="Undo (Ctrl+Z)" aria-label="Undo">
        <svg viewBox="0 0 16 16"><path d="M6 4 2 8l4 4V9h4a3 3 0 0 1 0 6H8v1.5h2a4.5 4.5 0 0 0 0-9H6z" /></svg>
      </button>
      <button class="icon" onclick={redo} disabled={!app.view} title="Redo (Ctrl+Shift+Z)" aria-label="Redo">
        <svg viewBox="0 0 16 16"><path d="m10 4 4 4-4 4V9H6a3 3 0 0 0 0 6h2v1.5H6a4.5 4.5 0 0 1 0-9h4z" /></svg>
      </button>
    </div>
    <div class="group">
      <button onclick={split} disabled={!app.view} title="Split at playhead (S)">Split</button>
      <button onclick={() => remove(false)} disabled={!app.selected.length} title="Delete (Del), close gap with Shift+Del">Delete</button>
    </div>
    <div class="group menu">
      <button
        class="ai"
        disabled={!app.view}
        onclick={(e) => {
          e.stopPropagation();
          aiOpen = !aiOpen;
        }}>AI edit ▾</button
      >
      {#if aiOpen}
        <div class="dropdown" role="menu">
          {#each ai as a (a.label)}
            <button
              role="menuitem"
              onclick={() => {
                aiOpen = false;
                void a.go();
              }}><strong>{a.label}</strong><span>{a.hint}</span></button
            >
          {/each}
        </div>
      {/if}
    </div>
    <span class="spacer"></span>
    {#if app.busy}<span class="busy"><i></i>{app.busy}</span>{/if}
    {#if app.status && !app.busy}<span class="status">{app.status}</span>{/if}
    <button class="primary" onclick={exportVideo} disabled={!app.view || !!app.busy} title="Export (Ctrl+E)">Export</button>
  </header>

  <main>
    <Preview />
    <Inspector />
  </main>

  <div class="splitter" role="separator" aria-orientation="horizontal" onpointerdown={onSplitDown} onpointermove={onSplitMove} onpointerup={() => (resizing = false)}></div>
  <Timeline bind:this={timeline} />

  {#if app.error}
    <div class="toast" role="alert">
      <span>{app.error}</span>
      <button class="ghost" onclick={() => (app.error = "")} aria-label="Dismiss">✕</button>
    </div>
  {/if}
</div>

<style>
  .shell {
    height: 100vh;
    display: grid;
    grid-template-columns: minmax(0, 1fr);
    grid-template-rows: 46px minmax(0, 1fr) 5px var(--tl);
  }
  .bar {
    display: flex;
    align-items: center;
    gap: 14px;
    padding: 0 12px;
    background: var(--bg-raised);
    border-bottom: 1px solid var(--line);
  }
  .brand {
    display: flex;
    align-items: center;
    gap: 7px;
    font-weight: 650;
    letter-spacing: -0.01em;
  }
  .brand svg {
    width: 20px;
    height: 20px;
    fill: none;
    stroke: var(--accent);
    stroke-width: 2.2;
    stroke-linecap: round;
  }
  .file {
    color: var(--text-dim);
    font-size: 12px;
    max-width: 220px;
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
  }
  .group {
    display: flex;
    gap: 4px;
  }
  .spacer {
    flex: 1;
  }
  main {
    display: grid;
    grid-template-columns: minmax(0, 1fr) 300px;
    min-height: 0;
  }
  .splitter {
    cursor: ns-resize;
    background: var(--bg-raised);
  }
  .splitter:hover {
    background: var(--line-strong);
  }
  .menu {
    position: relative;
  }
  .ai {
    color: var(--accent);
  }
  .dropdown {
    position: absolute;
    top: calc(100% + 6px);
    left: 0;
    z-index: 20;
    width: 270px;
    padding: 5px;
    background: var(--bg-raised);
    border: 1px solid var(--line-strong);
    border-radius: 8px;
    box-shadow: 0 12px 32px rgb(0 0 0 / 0.45);
    display: grid;
  }
  .dropdown button {
    display: grid;
    justify-items: start;
    gap: 1px;
    text-align: left;
    background: none;
    padding: 7px 9px;
  }
  .dropdown button:hover {
    background: var(--bg-hover);
  }
  .dropdown span {
    font-size: 12px;
    color: var(--text-dim);
  }
  .busy,
  .status {
    font-size: 12px;
    color: var(--text-dim);
    display: flex;
    align-items: center;
    gap: 8px;
  }
  .busy i {
    width: 12px;
    height: 12px;
    border-radius: 50%;
    border: 2px solid var(--line-strong);
    border-top-color: var(--accent);
    animation: spin 0.8s linear infinite;
  }
  @keyframes spin {
    to {
      transform: rotate(1turn);
    }
  }
  .toast {
    position: fixed;
    left: 50%;
    bottom: 20px;
    transform: translateX(-50%);
    max-width: min(720px, 90vw);
    display: flex;
    gap: 12px;
    align-items: flex-start;
    padding: 10px 12px;
    border-radius: 8px;
    background: #3a1d22;
    border: 1px solid #6b2a33;
    color: #ffd9dd;
    font-size: 12.5px;
    white-space: pre-wrap;
    z-index: 50;
  }
</style>
