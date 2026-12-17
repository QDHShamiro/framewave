<script lang="ts">
  import { run } from "./state.svelte";
  import type { Clip } from "./types";

  let { clip }: { clip: Clip } = $props();

  type Tab = "in" | "out" | "loop" | "text";
  const MOTIONS = [
    "fade", "pop", "zoom_in", "zoom_out", "slide_left", "slide_right", "slide_up", "slide_down", "whip",
    "spin", "drop", "rise", "blur", "swing", "wipe_right", "wipe_left", "wipe_up", "wipe_down",
  ];
  const LOOPS = ["pulse", "heartbeat", "float", "swing", "wiggle", "shake", "flicker", "spin"];
  const TEXTS = [
    "typewriter", "words", "pop", "rise", "karaoke", "highlight", "blur_in", "reveal", "wave", "glitch", "bounce",
  ];

  let tab = $state<Tab>("in");
  const isText = $derived(!!clip.text);
  const tabs = $derived<Tab[]>(isText ? ["in", "out", "loop", "text"] : ["in", "out", "loop"]);
  const names = $derived(tab === "loop" ? LOOPS : tab === "text" ? TEXTS : MOTIONS);

  const textAnim = $derived(clip.text?.anim as { style: string; per?: number } | undefined);
  const current = $derived(
    tab === "in" ? clip.animate?.in?.preset
    : tab === "out" ? clip.animate?.out?.preset
    : tab === "loop" ? clip.animate?.loop?.preset
    : textAnim?.style,
  );
  const timing = $derived(
    tab === "in" ? (clip.animate?.in?.duration ?? 0.5)
    : tab === "out" ? (clip.animate?.out?.duration ?? 0.5)
    : tab === "loop" ? (clip.animate?.loop?.period ?? 1)
    : (textAnim?.per ?? 0),
  );
  const timingLabel = $derived(tab === "loop" ? "Cycle" : tab === "text" ? "Per word" : "Length");
  const timingMax = $derived(tab === "loop" ? 4 : tab === "text" ? 1 : Math.max(0.1, Math.min(3, clip.duration)));
  const used = $derived({
    in: !!clip.animate?.in,
    out: !!clip.animate?.out,
    loop: !!clip.animate?.loop,
    text: !!textAnim,
  });

  function args(name: string, time: number): Record<string, unknown> {
    const a: Record<string, unknown> = { clip: clip.id };
    if (tab === "in") Object.assign(a, { in: name, in_duration: time });
    if (tab === "out") Object.assign(a, { out: name, out_duration: time });
    if (tab === "loop") Object.assign(a, { loop: name, period: time });
    if (tab === "text") Object.assign(a, { text: name, per: time });
    return a;
  }
  function pick(name: string) {
    void run("animate", args(name === current ? "none" : name, timing));
  }
  function retime(e: Event) {
    const v = parseFloat((e.currentTarget as HTMLInputElement).value);
    if (current && Number.isFinite(v)) void run("animate", args(current, v));
  }
  const pretty = (n: string) => n.replace("_", " ");
</script>

<div class="anim">
  <div class="tabs" role="tablist">
    {#each tabs as t (t)}
      <button role="tab" class:on={tab === t} class:used={used[t]} aria-selected={tab === t} onclick={() => (tab = t)}>{t}</button>
    {/each}
  </div>
  <div class="grid">
    {#each names as n (n)}
      <button class="tile" class:on={current === n} data-preset={n} title={pretty(n)} onclick={() => pick(n)}>
        <span class="demo {tab === 'loop' ? 'l' : tab === 'text' ? 't' : tab}-{n}">{tab === "text" ? "Aa Bb" : ""}</span>
        <span class="name">{pretty(n)}</span>
      </button>
    {/each}
  </div>
  {#if current}
    <label class="time">{timingLabel}
      <input type="range" min={tab === "text" ? 0 : 0.05} max={timingMax} step="0.05" value={timing} onchange={retime} />
      <span>{tab === "text" && timing === 0 ? "auto" : `${timing.toFixed(2)} s`}</span>
    </label>
  {/if}
</div>

<style>
  .anim {
    display: grid;
    gap: 8px;
  }
  .tabs {
    display: flex;
    gap: 2px;
    background: var(--bg-raised);
    border-radius: 6px;
    padding: 2px;
  }
  .tabs button {
    flex: 1;
    padding: 4px 0;
    font-size: 12px;
    text-transform: capitalize;
    background: transparent;
    border: 0;
    border-radius: 4px;
    color: var(--text-dim);
    position: relative;
  }
  .tabs button.on {
    background: var(--bg-hover);
    color: var(--text);
  }
  .tabs button.used::after {
    content: "";
    position: absolute;
    top: 4px;
    right: 6px;
    width: 5px;
    height: 5px;
    border-radius: 50%;
    background: var(--accent);
  }
  .grid {
    display: grid;
    grid-template-columns: repeat(3, 1fr);
    gap: 6px;
  }
  .tile {
    display: grid;
    justify-items: center;
    gap: 4px;
    padding: 6px 2px 5px;
    border-radius: 6px;
    border: 1px solid var(--line);
    background: var(--bg-raised);
    overflow: hidden;
  }
  .tile:hover {
    background: var(--bg-hover);
  }
  .tile.on {
    border-color: var(--accent);
    box-shadow: 0 0 0 1px var(--accent) inset;
  }
  .name {
    font-size: 12px;
    color: var(--text-dim);
    text-transform: capitalize;
    white-space: nowrap;
  }
  .tile.on .name {
    color: var(--text);
  }
  .demo {
    width: 26px;
    height: 18px;
    border-radius: 3px;
    background: linear-gradient(135deg, var(--accent), #8b5cf6);
    line-height: 18px;
    color: white;
    font-weight: 700;
    text-align: center;
  }
  .demo[class*=" t-"] {
    width: auto;
    padding: 0 3px;
    background: none;
    color: var(--text);
    font-size: 12px;
  }
  .time {
    display: grid;
    grid-template-columns: auto 1fr 52px;
    gap: 8px;
    align-items: center;
    font-size: 12px;
    color: var(--text-dim);
  }
  .time span {
    text-align: right;
    font-variant-numeric: tabular-nums;
  }

  /* Hover previews: a rough sketch of each preset, run on hover / when picked. */
  .tile:hover .demo,
  .tile.on .demo {
    animation-duration: 1.1s;
    animation-iteration-count: infinite;
  }
  .tile:hover .in-fade, .tile.on .in-fade { animation-name: fade; }
  .tile:hover .in-pop, .tile.on .in-pop { animation-name: pop; animation-timing-function: cubic-bezier(.34,1.56,.64,1); }
  .tile:hover .in-zoom_in, .tile.on .in-zoom_in { animation-name: zin; }
  .tile:hover .in-zoom_out, .tile.on .in-zoom_out { animation-name: zout; }
  .tile:hover .in-slide_left, .tile.on .in-slide_left { animation-name: sl; animation-timing-function: cubic-bezier(.16,1,.3,1); }
  .tile:hover .in-slide_right, .tile.on .in-slide_right { animation-name: sr; animation-timing-function: cubic-bezier(.16,1,.3,1); }
  .tile:hover .in-slide_up, .tile.on .in-slide_up { animation-name: su; animation-timing-function: cubic-bezier(.16,1,.3,1); }
  .tile:hover .in-slide_down, .tile.on .in-slide_down { animation-name: sd; animation-timing-function: cubic-bezier(.16,1,.3,1); }
  .tile:hover .in-whip, .tile.on .in-whip { animation-name: whip; animation-timing-function: cubic-bezier(.16,1,.3,1); }
  .tile:hover .in-spin, .tile.on .in-spin { animation-name: spin-in; }
  .tile:hover .in-drop, .tile.on .in-drop { animation-name: drop; }
  .tile:hover .in-rise, .tile.on .in-rise { animation-name: rise; }
  .tile:hover .in-blur, .tile.on .in-blur { animation-name: blur; }
  .tile:hover .in-swing, .tile.on .in-swing { animation-name: swing-in; transform-origin: top center; }
  .tile:hover .in-wipe_right, .tile.on .in-wipe_right { animation-name: wr; }
  .tile:hover .in-wipe_left, .tile.on .in-wipe_left { animation-name: wl; }
  .tile:hover .in-wipe_up, .tile.on .in-wipe_up { animation-name: wu; }
  .tile:hover .in-wipe_down, .tile.on .in-wipe_down { animation-name: wd; }
  .tile:hover [class*=" out-"], .tile.on [class*=" out-"] { animation-direction: reverse; }
  .tile:hover .out-fade, .tile.on .out-fade { animation-name: fade; }
  .tile:hover .out-pop, .tile.on .out-pop { animation-name: pop; }
  .tile:hover .out-zoom_in, .tile.on .out-zoom_in { animation-name: zin; }
  .tile:hover .out-zoom_out, .tile.on .out-zoom_out { animation-name: zout; }
  .tile:hover .out-slide_left, .tile.on .out-slide_left { animation-name: sr; }
  .tile:hover .out-slide_right, .tile.on .out-slide_right { animation-name: sl; }
  .tile:hover .out-slide_up, .tile.on .out-slide_up { animation-name: sd; }
  .tile:hover .out-slide_down, .tile.on .out-slide_down { animation-name: su; }
  .tile:hover .out-whip, .tile.on .out-whip { animation-name: whip; }
  .tile:hover .out-spin, .tile.on .out-spin { animation-name: spin-in; }
  .tile:hover .out-drop, .tile.on .out-drop { animation-name: drop; }
  .tile:hover .out-rise, .tile.on .out-rise { animation-name: rise; }
  .tile:hover .out-blur, .tile.on .out-blur { animation-name: blur; }
  .tile:hover .out-swing, .tile.on .out-swing { animation-name: swing-in; transform-origin: top center; }
  .tile:hover .out-wipe_right, .tile.on .out-wipe_right { animation-name: wl; }
  .tile:hover .out-wipe_left, .tile.on .out-wipe_left { animation-name: wr; }
  .tile:hover .out-wipe_up, .tile.on .out-wipe_up { animation-name: wd; }
  .tile:hover .out-wipe_down, .tile.on .out-wipe_down { animation-name: wu; }
  .tile:hover .l-pulse, .tile.on .l-pulse { animation-name: pulse; animation-timing-function: ease-in-out; }
  .tile:hover .l-heartbeat, .tile.on .l-heartbeat { animation-name: beat; }
  .tile:hover .l-float, .tile.on .l-float { animation-name: float; animation-timing-function: ease-in-out; }
  .tile:hover .l-swing, .tile.on .l-swing { animation-name: swing; animation-timing-function: ease-in-out; }
  .tile:hover .l-wiggle, .tile.on .l-wiggle { animation-name: wiggle; animation-duration: 0.5s; }
  .tile:hover .l-shake, .tile.on .l-shake { animation-name: shake; animation-duration: 0.3s; }
  .tile:hover .l-flicker, .tile.on .l-flicker { animation-name: flicker; animation-timing-function: steps(1); }
  .tile:hover .l-spin, .tile.on .l-spin { animation-name: spin; animation-timing-function: linear; }
  .tile:hover [class*=" t-"], .tile.on [class*=" t-"] { animation-duration: 1.4s; }
  .tile:hover .t-typewriter, .tile.on .t-typewriter { animation-name: type; animation-timing-function: steps(5); }
  .tile:hover .t-words, .tile.on .t-words { animation-name: type; animation-timing-function: steps(2); }
  .tile:hover .t-pop, .tile.on .t-pop { animation-name: pop; }
  .tile:hover .t-rise, .tile.on .t-rise { animation-name: rise; }
  .tile:hover .t-karaoke, .tile.on .t-karaoke { animation-name: kara; animation-timing-function: steps(1); }
  .tile:hover .t-highlight, .tile.on .t-highlight { animation-name: kara; }
  .tile:hover .t-blur_in, .tile.on .t-blur_in { animation-name: blur-in; animation-timing-function: ease-out; }
  .tile:hover .t-reveal, .tile.on .t-reveal { animation-name: reveal; animation-timing-function: cubic-bezier(.16,1,.3,1); }
  .tile:hover .t-wave, .tile.on .t-wave { animation-name: wave; animation-timing-function: ease-in-out; }
  .tile:hover .t-glitch, .tile.on .t-glitch { animation-name: glitch; animation-timing-function: steps(1); }
  .tile:hover .t-bounce, .tile.on .t-bounce { animation-name: bounce; }

  @keyframes fade { from { opacity: 0; } 60%, to { opacity: 1; } }
  @keyframes pop { from { transform: scale(0.3); opacity: 0; } 50%, to { transform: scale(1); opacity: 1; } }
  @keyframes zin { from { transform: scale(0.5); opacity: 0; } 60%, to { transform: none; opacity: 1; } }
  @keyframes zout { from { transform: scale(1.6); opacity: 0; } 60%, to { transform: none; opacity: 1; } }
  @keyframes sl { from { transform: translateX(30px); } 60%, to { transform: none; } }
  @keyframes sr { from { transform: translateX(-30px); } 60%, to { transform: none; } }
  @keyframes su { from { transform: translateY(20px); } 60%, to { transform: none; } }
  @keyframes sd { from { transform: translateY(-20px); } 60%, to { transform: none; } }
  @keyframes whip { from { transform: translateX(30px); filter: blur(4px); } 40%, to { transform: none; filter: none; } }
  @keyframes spin-in { from { transform: rotate(-180deg) scale(0.5); opacity: 0; } 60%, to { transform: none; opacity: 1; } }
  @keyframes drop { from { transform: translateY(-22px); } 30% { transform: none; } 40% { transform: translateY(-6px); } 50%, to { transform: none; } }
  @keyframes rise { from { transform: translateY(8px); opacity: 0; } 60%, to { transform: none; opacity: 1; } }
  @keyframes blur { from { filter: blur(6px); opacity: 0; } 60%, to { filter: none; opacity: 1; } }
  @keyframes swing-in { from { transform: rotate(-30deg); } 25% { transform: rotate(12deg); } 40% { transform: rotate(-5deg); } 55%, to { transform: none; } }
  @keyframes wr { from { clip-path: inset(0 100% 0 0); } 60%, to { clip-path: inset(0); } }
  @keyframes wl { from { clip-path: inset(0 0 0 100%); } 60%, to { clip-path: inset(0); } }
  @keyframes wu { from { clip-path: inset(100% 0 0 0); } 60%, to { clip-path: inset(0); } }
  @keyframes wd { from { clip-path: inset(0 0 100% 0); } 60%, to { clip-path: inset(0); } }
  @keyframes pulse { 50% { transform: scale(1.15); } }
  @keyframes beat { 10% { transform: scale(1.2); } 20% { transform: none; } 30% { transform: scale(1.12); } 40% { transform: none; } }
  @keyframes float { 50% { transform: translateY(-4px); } }
  @keyframes swing { 25% { transform: rotate(10deg); } 75% { transform: rotate(-10deg); } }
  @keyframes wiggle { 25% { transform: rotate(5deg); } 75% { transform: rotate(-5deg); } }
  @keyframes shake { 25% { transform: translate(2px, -1px); } 50% { transform: translate(-2px, 1px); } 75% { transform: translate(1px, 2px); } }
  @keyframes flicker { 20% { opacity: 0.5; } 40% { opacity: 1; } 70% { opacity: 0.7; } 80% { opacity: 1; } }
  @keyframes spin { to { transform: rotate(360deg); } }
  @keyframes type { from { clip-path: inset(0 100% 0 0); } 80%, to { clip-path: inset(0); } }
  @keyframes kara { from { color: var(--text); } 50%, to { color: #ffd400; } }
  @keyframes blur-in { from { filter: blur(4px); opacity: 0; transform: scale(1.15); } 50%, to { filter: none; opacity: 1; transform: none; } }
  /* The clip shrinks as fast as the text rises, so it shows only inside its line. */
  @keyframes reveal { from { transform: translateY(100%); clip-path: inset(0 0 100% 0); } 60%, to { transform: none; clip-path: inset(0); } }
  @keyframes wave { 25% { transform: translateY(-3px) skewX(-6deg); } 75% { transform: translateY(3px) skewX(6deg); } }
  @keyframes glitch {
    15% { transform: translateX(-2px); text-shadow: 2px 0 #f00, -2px 0 #00f; }
    30% { transform: translateX(2px); text-shadow: -2px 0 #f00, 2px 0 #00f; opacity: 0.4; }
    45%, to { transform: none; text-shadow: none; opacity: 1; }
  }
  @keyframes bounce { from { transform: translateY(-16px); opacity: 0; } 15% { opacity: 1; } 35% { transform: none; } 45% { transform: translateY(-5px); } 55% { transform: none; } 62% { transform: translateY(-2px); } 68%, to { transform: none; } }
</style>
