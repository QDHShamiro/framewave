<script lang="ts">
  // Speed curve from one keyframe to the next, like the graph editor in
  // After Effects: drag the two handles (or use the arrow keys) and the
  // curve is saved as bezier(x1,y1,x2,y2). Named curves are drawn as they
  // run; dragging turns them into an editable bezier.
  import { bezierAt, bezierName, ease, handlesOf, isBezier, type Handles } from "./anim";

  let { value, onchange }: { value?: string; onchange: (ease: string) => void } = $props();

  const W = 150;
  const H = 110;
  const PAD = 8;
  // y runs from -0.4 to 1.4, so overshoot (back, elastic) stays visible.
  const LO = -0.4;
  const HI = 1.4;

  let svg: SVGSVGElement | undefined = $state();
  let drag: Handles | null = $state(null);
  let which = 0;

  const h = $derived(drag ?? handlesOf(value));
  const exact = $derived(drag !== null || isBezier(value));
  const sx = (x: number) => PAD + x * (W - 2 * PAD);
  const sy = (y: number) => PAD + ((HI - y) / (HI - LO)) * (H - 2 * PAD);
  const path = $derived(
    Array.from({ length: 61 }, (_, i) => {
      const x = i / 60;
      const y = drag ? bezierAt(drag, x) : ease(value, x);
      return `${i ? "L" : "M"}${sx(x).toFixed(1)},${sy(y).toFixed(1)}`;
    }).join(" "),
  );

  const clamp = (v: number, lo: number, hi: number) => Math.min(hi, Math.max(lo, v));

  function point(e: PointerEvent): [number, number] {
    const r = svg!.getBoundingClientRect();
    const px = ((e.clientX - r.left) / r.width) * W;
    const py = ((e.clientY - r.top) / r.height) * H;
    return [clamp((px - PAD) / (W - 2 * PAD), 0, 1), clamp(HI - ((py - PAD) / (H - 2 * PAD)) * (HI - LO), LO, HI)];
  }

  function grab(i: number, e: PointerEvent) {
    which = i;
    drag = [...h] as Handles;
    svg?.setPointerCapture(e.pointerId);
    e.preventDefault();
  }

  function move(e: PointerEvent) {
    if (!drag) return;
    const [x, y] = point(e);
    const d = [...drag] as Handles;
    d[which * 2] = x;
    d[which * 2 + 1] = y;
    drag = d;
  }

  function drop() {
    if (!drag) return;
    const name = bezierName(drag);
    drag = null;
    if (name !== value) onchange(name);
  }

  function key(i: number, e: KeyboardEvent) {
    const step = e.shiftKey ? 0.1 : 0.02;
    const [dx, dy] =
      ({ ArrowLeft: [-step, 0], ArrowRight: [step, 0], ArrowUp: [0, step], ArrowDown: [0, -step] } as Record<string, [number, number]>)[e.key] ?? [0, 0];
    if (!dx && !dy) return;
    e.preventDefault();
    const d = [...h] as Handles;
    d[i * 2] = clamp(d[i * 2] + dx, 0, 1);
    d[i * 2 + 1] = clamp(d[i * 2 + 1] + dy, LO, HI);
    onchange(bezierName(d));
  }
</script>

<svg
  bind:this={svg}
  class="curve"
  viewBox="0 0 {W} {H}"
  onpointermove={move}
  onpointerup={drop}
  onpointercancel={drop}
  role="group"
  aria-label="Speed curve to the next keyframe"
>
  <rect class="box" x={sx(0)} y={sy(1)} width={sx(1) - sx(0)} height={sy(0) - sy(1)} />
  <line class="arm" x1={sx(0)} y1={sy(0)} x2={sx(h[0])} y2={sy(h[1])} />
  <line class="arm" x1={sx(1)} y1={sy(1)} x2={sx(h[2])} y2={sy(h[3])} />
  <path class="line" d={path} />
  {#each [0, 1] as i (i)}
    <circle
      class="handle"
      class:dim={!exact}
      cx={sx(h[i * 2])}
      cy={sy(h[i * 2 + 1])}
      r="5"
      tabindex="0"
      role="slider"
      aria-label={i ? "Ease into the next keyframe" : "Ease out of this keyframe"}
      aria-valuemin={0}
      aria-valuemax={1}
      aria-valuenow={+h[i * 2].toFixed(2)}
      aria-valuetext={`${h[i * 2].toFixed(2)}, ${h[i * 2 + 1].toFixed(2)}`}
      onpointerdown={(e) => grab(i, e)}
      onkeydown={(e) => key(i, e)}
    />
  {/each}
</svg>

<style>
  .curve {
    grid-column: 2 / -1;
    width: 100%;
    max-width: 180px;
    touch-action: none;
    background: var(--panel-2, #1b1d22);
    border-radius: 4px;
  }
  .box {
    fill: none;
    stroke: var(--border, #333);
    stroke-dasharray: 2 3;
  }
  .arm {
    stroke: var(--text-dim, #888);
    stroke-width: 1;
  }
  .line {
    fill: none;
    stroke: var(--accent, #f5b942);
    stroke-width: 2;
  }
  .handle {
    fill: var(--text, #eee);
    stroke: var(--accent, #f5b942);
    stroke-width: 1.5;
    cursor: grab;
  }
  .handle.dim {
    opacity: 0.45;
  }
  .handle:focus-visible {
    outline: none;
    stroke-width: 3;
  }
</style>
