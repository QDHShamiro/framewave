<script lang="ts">
  import { app, run, selectedClip } from "./state.svelte";
  import { clipKind, clipLabel, num } from "./types";
  import AnimField from "./AnimField.svelte";
  import AnimPresets from "./AnimPresets.svelte";

  const sel = $derived(selectedClip());
  const effects = $derived(app.plugins.filter((p) => p.kind === "effect"));
  const transitions = $derived(app.plugins.filter((p) => p.kind === "transition"));
  const BLENDS = [
    "normal", "add", "screen", "multiply", "overlay", "soft_light", "hard_light",
    "darken", "lighten", "difference", "exclusion", "color_dodge", "color_burn",
  ];
  const RAMPS = ["montage", "hero", "bullet", "flash_in", "flash_out", "speed_up", "slow_down", "jump_cut"];
  let addFx = $state("");
  /** Clip whose look "Paste style" copies (transform, effects, animation, blend, text style). */
  let styleFrom = $state<string | null>(null);
  let addTr = $state("");

  /** One `set` edit: a single undo step, run when an input is committed. */
  function set(path: string, value: unknown) {
    if (sel) void run("set", { clip: sel.clip.id, path, value });
  }
  /** Speed curve preset; keeps the same footage, so the length changes. */
  function ramp(preset: string) {
    if (sel && preset) void run("ramp", { clip: sel.clip.id, preset });
  }
  function pasteStyle() {
    if (sel && styleFrom && styleFrom !== sel.clip.id) void run("style", { from: styleFrom, to: [sel.clip.id] });
  }
  function numIn(path: string) {
    return (e: Event) => {
      const v = parseFloat((e.currentTarget as HTMLInputElement).value);
      if (Number.isFinite(v)) set(path, v);
    };
  }
  function paramSpec(plugin: string, id: string) {
    return app.plugins.find((p) => p.id === plugin)?.params?.find((q) => q.id === id);
  }
  function paramIds(plugin: string, given: Record<string, unknown> | undefined): string[] {
    const spec = app.plugins.find((p) => p.id === plugin)?.params?.map((p) => p.id) ?? [];
    return [...new Set([...spec, ...Object.keys(given ?? {})])];
  }
  async function addEffect() {
    if (!sel || !addFx) return;
    await run("effect", { clip: sel.clip.id, plugin: addFx, params: [] });
    addFx = "";
  }
  async function removeEffect(index: number) {
    if (sel) await run("apply", { ops: [{ op: "remove_effect", clip: sel.clip.id, index }] });
  }
  async function setTransition() {
    if (!sel || !addTr) return;
    await run("transition", { clip: sel.clip.id, plugin: addTr, duration: 0.5, params: [] });
    addTr = "";
  }
  async function removeTransition() {
    if (sel) await run("apply", { ops: [{ op: "remove_transition", clip: sel.clip.id }] });
  }
  async function setSettings(field: "width" | "height" | "fps", e: Event) {
    const v = parseFloat((e.currentTarget as HTMLInputElement).value);
    if (Number.isFinite(v) && v > 0) await run("apply", { ops: [{ op: "set_settings", [field]: v }] });
  }
</script>

<aside class="inspector">
  {#if sel}
    {@const c = sel.clip}
    <header>
      <span class="kind {clipKind(c)}">{clipKind(c)}</span>
      <h2 title={clipLabel(c)}>{clipLabel(c)}</h2>
      <span class="id">{c.id} · {sel.track.id}</span>
    </header>

    <div class="group">
      <label>Name <input value={c.name ?? ""} placeholder={clipLabel(c)} onchange={(e) => set("name", e.currentTarget.value || null)} /></label>
      <div class="grid3">
        <label>Start <input type="number" step="0.01" value={c.start.toFixed(3)} onchange={numIn("start")} /></label>
        <label>Length <input type="number" step="0.01" min="0.01" value={c.duration.toFixed(3)} onchange={numIn("duration")} /></label>
        <label>In <input type="number" step="0.01" min="0" value={(c.in ?? 0).toFixed(3)} onchange={numIn("in")} /></label>
      </div>
      {#if c.text}
        <label>Text <textarea rows="2" value={c.text.content} onchange={(e) => set("text.content", e.currentTarget.value)}></textarea></label>
      {/if}
      {#if c.src}<p class="src" title={c.src}>{c.src}</p>{/if}
      <div class="row">
        <button onclick={() => (styleFrom = c.id)} title="Remember the look of this clip">Copy style</button>
        <button onclick={pasteStyle} disabled={!styleFrom || styleFrom === c.id} title="Transform, effects, animation, blend and text style">Paste style{styleFrom && styleFrom !== c.id ? ` from ${styleFrom}` : ""}</button>
      </div>
    </div>

    <div class="group">
      <h3>Picture</h3>
      {#if clipKind(c) !== "adjust"}
        <AnimField clip={c} path="transform.x" label="X" min={-app.view!.project.settings.width} max={app.view!.project.settings.width} step={1} show={(v) => v.toFixed(0)} />
        <AnimField clip={c} path="transform.y" label="Y" min={-app.view!.project.settings.height} max={app.view!.project.settings.height} step={1} show={(v) => v.toFixed(0)} />
        <AnimField clip={c} path="transform.scale" label="Scale" min={0.05} max={4} fallback={1} />
        <AnimField clip={c} path="transform.rotation" label="Rotation" min={-360} max={360} step={1} show={(v) => `${v.toFixed(0)}°`} />
      {/if}
      <AnimField clip={c} path="transform.opacity" label="Opacity" min={0} max={1} fallback={1} show={(v) => `${Math.round(v * 100)}%`} />
      {#if c.src}
        <AnimField clip={c} path="speed" label="Speed" min={0.1} max={4} step={0.05} fallback={1} show={(v) => `${v.toFixed(2)}×`} />
        <label>Speed ramp
          <select class="ramp" value="" onchange={(e) => { ramp(e.currentTarget.value); e.currentTarget.value = ""; }}>
            <option value="">Pick a curve…</option>
            {#each RAMPS as r (r)}<option value={r}>{r.replace("_", " ")}</option>{/each}
            <option value="none">Back to 1×</option>
          </select>
        </label>
      {/if}
      <label>Blend
        <select value={c.blend ?? "normal"} onchange={(e) => set("blend", e.currentTarget.value)}>
          {#each BLENDS as b (b)}<option value={b}>{b.replace("_", " ")}</option>{/each}
        </select>
      </label>
      <label>Fit
        <select value={c.transform?.fit ?? "contain"} onchange={(e) => set("transform.fit", e.currentTarget.value)}>
          <option value="contain">Contain</option>
          <option value="cover">Cover</option>
          <option value="stretch">Stretch</option>
          <option value="none">Original size</option>
        </select>
      </label>
    </div>

    {#if clipKind(c) !== "adjust" && sel.track.kind === "video"}
      <div class="group">
        <h3>Animation</h3>
        <AnimPresets clip={c} />
      </div>
    {/if}

    <div class="group">
      <h3>Sound</h3>
      <AnimField clip={c} path="volume" label="Volume" min={0} max={2} fallback={1} show={(v) => `${Math.round(v * 100)}%`} />
      <label class="check"><input type="checkbox" checked={!!c.muted} onchange={(e) => set("muted", e.currentTarget.checked)} /> Muted</label>
      {#if c.src && sel.track.kind === "video" && !c.muted}
        <button onclick={() => run("detach", { clip: c.id })} title="Sound on its own audio track, for J and L cuts">Detach audio</button>
      {/if}
    </div>

    <div class="group">
      <h3>Effects</h3>
      {#each c.effects ?? [] as fx, i (i)}
        <div class="fx">
          <div class="fxhead">
            <strong>{fx.plugin}</strong>
            <label class="check"><input type="checkbox" checked={!fx.disabled} onchange={(e) => set(`effects.${i}.disabled`, !e.currentTarget.checked)} /> on</label>
            <button class="ghost" onclick={() => removeEffect(i)} aria-label="Remove effect">✕</button>
          </div>
          {#each paramIds(fx.plugin, fx.params) as id (id)}
            {@const spec = paramSpec(fx.plugin, id)}
            {@const v = num(fx.params?.[id], spec?.default ?? 0)}
            <AnimField clip={c} path={`effects.${i}.params.${id}`} label={spec?.label || id} min={spec?.min ?? 0} max={spec?.max ?? Math.max(1, v * 2)} fallback={spec?.default ?? 0} />
          {/each}
        </div>
      {/each}
      <div class="add">
        <select bind:value={addFx}>
          <option value="">Add effect…</option>
          {#each effects as p (p.id)}<option value={p.id}>{p.name || p.id}</option>{/each}
        </select>
        <button onclick={addEffect} disabled={!addFx}>Add</button>
      </div>
    </div>

    <div class="group">
      <h3>Transition in</h3>
      {#if c.transition}
        <div class="fxhead">
          <strong>{c.transition.plugin}</strong>
          <input class="short" type="number" step="0.05" min="0.05" value={c.transition.duration} onchange={numIn("transition.duration")} /> s
          <button class="ghost" onclick={removeTransition} aria-label="Remove transition">✕</button>
        </div>
      {/if}
      <div class="add">
        <select bind:value={addTr}>
          <option value="">{c.transition ? "Change…" : "Add transition…"}</option>
          {#each transitions as p (p.id)}<option value={p.id}>{p.name || p.id}</option>{/each}
        </select>
        <button onclick={setTransition} disabled={!addTr}>Set</button>
      </div>
    </div>
  {:else if app.view}
    {@const s = app.view.project.settings}
    <header><h2>{app.view.name}</h2><span class="id">{app.view.path}</span></header>
    <div class="group">
      <h3>Canvas</h3>
      <div class="grid3">
        <label>Width <input type="number" value={s.width} onchange={(e) => setSettings("width", e)} /></label>
        <label>Height <input type="number" value={s.height} onchange={(e) => setSettings("height", e)} /></label>
        <label>FPS <input type="number" value={s.fps} onchange={(e) => setSettings("fps", e)} /></label>
      </div>
      <p class="hint">
        {app.view.project.tracks.length} tracks · {app.view.project.tracks.reduce((n, t) => n + t.clips.length, 0)} clips ·
        {app.view.duration.toFixed(2)} s
      </p>
    </div>
    {#if app.view.issues.length}
      <div class="group">
        <h3>Issues</h3>
        {#each app.view.issues as is, i (i)}<p class="issue {is.level}">{is.message}</p>{/each}
      </div>
    {/if}
    <div class="group">
      <h3>Tips</h3>
      <p class="hint">Click a clip to edit it. Drag clips to move them, drag their edges to trim. <kbd>S</kbd> splits at the playhead.</p>
      <p class="hint">AI agents can edit this project at the same time (<code>framewave mcp</code>); their changes show up here live.</p>
    </div>
  {/if}
</aside>

<style>
  .inspector {
    border-left: 1px solid var(--line);
    background: var(--bg);
    overflow-y: auto;
    padding: 14px 14px 24px;
    display: flex;
    flex-direction: column;
    gap: 14px;
    min-height: 0;
  }
  header {
    display: grid;
    gap: 3px;
  }
  h2 {
    font-size: 14px;
    font-weight: 600;
    white-space: nowrap;
    overflow: hidden;
    text-overflow: ellipsis;
  }
  h3 {
    font-size: 11px;
    text-transform: uppercase;
    letter-spacing: 0.08em;
    color: var(--text-dim);
    font-weight: 600;
  }
  .id,
  .src,
  .hint {
    font-size: 12px;
    color: var(--text-dim);
    overflow-wrap: anywhere;
  }
  .kind {
    justify-self: start;
    font: 600 11px var(--mono);
    text-transform: uppercase;
    padding: 1px 6px;
    border-radius: 4px;
    background: var(--clip-video);
  }
  .kind.text {
    background: var(--clip-text);
  }
  .kind.shape {
    background: var(--clip-shape);
  }
  .kind.color {
    background: var(--clip-color);
  }
  .kind.adjust {
    background: var(--clip-adjust);
  }
  .group {
    display: grid;
    gap: 8px;
    padding-top: 12px;
    border-top: 1px solid var(--line);
  }
  label {
    display: grid;
    gap: 4px;
    font-size: 12px;
    color: var(--text-dim);
  }
  .grid3 {
    display: grid;
    grid-template-columns: repeat(3, 1fr);
    gap: 6px;
  }
  .check {
    display: flex;
    align-items: center;
    gap: 6px;
  }
  .fx {
    display: grid;
    gap: 6px;
    padding: 8px;
    border-radius: 6px;
    background: var(--bg-raised);
  }
  .fxhead {
    display: flex;
    align-items: center;
    gap: 8px;
    font-size: 12px;
  }
  .fxhead strong {
    flex: 1;
  }
  .add {
    display: flex;
    gap: 6px;
  }
  .add select {
    flex: 1;
  }
  .row {
    display: flex;
    gap: 6px;
  }
  .row button {
    flex: 1;
    min-width: 0;
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
  }
  .short {
    width: 64px;
  }
  .issue {
    font-size: 12px;
  }
  .issue.error {
    color: var(--danger);
  }
  .issue.warning {
    color: var(--warn);
  }
</style>
