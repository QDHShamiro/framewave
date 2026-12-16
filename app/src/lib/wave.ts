import { convertFileSrc } from "@tauri-apps/api/core";

/** Peaks per second the backend sends (one byte each). */
const RATE = 100;
const base = convertFileSrc("wave", "fwwave");
const cache = new Map<string, Promise<Uint8Array | null>>();

function load(src: string): Promise<Uint8Array | null> {
  let p = cache.get(src);
  if (!p) {
    p = fetch(`${base}?src=${encodeURIComponent(src)}`)
      .then(async (r) => (r.ok ? new Uint8Array(await r.arrayBuffer()) : null))
      .catch(() => null);
    cache.set(src, p);
  }
  return p;
}

export interface WaveParams {
  src: string;
  /** Source time at the clip start, in seconds. */
  from: number;
  speed: number;
  duration: number;
  pps: number;
  color: string;
}

function draw(canvas: HTMLCanvasElement, peaks: Uint8Array, w: WaveParams) {
  const cssW = Math.max(1, Math.round(w.duration * w.pps));
  const cssH = canvas.clientHeight || 40;
  const dpr = window.devicePixelRatio || 1;
  const width = Math.min(8192, Math.round(cssW * dpr));
  const height = Math.round(cssH * dpr);
  canvas.width = width;
  canvas.height = height;
  const g = canvas.getContext("2d");
  if (!g) return;
  g.clearRect(0, 0, width, height);
  g.fillStyle = w.color;
  const mid = height / 2;
  const secPerPx = (w.duration * w.speed) / width;
  for (let x = 0; x < width; x++) {
    const a = Math.floor((w.from + x * secPerPx) * RATE);
    const b = Math.max(a + 1, Math.floor((w.from + (x + 1) * secPerPx) * RATE));
    let peak = 0;
    for (let i = Math.max(0, a); i < Math.min(b, peaks.length); i++) if (peaks[i] > peak) peak = peaks[i];
    // sqrt makes quiet parts visible without flattening the loud ones.
    const h = Math.sqrt(peak / 255) * (mid - 1);
    if (h > 0.5) g.fillRect(x, mid - h, 1, h * 2);
  }
}

/** Svelte action: draws the waveform of a clip into a canvas. */
export function wave(canvas: HTMLCanvasElement, params: WaveParams) {
  let current = params;
  let token = 0;
  const run = () => {
    const mine = ++token;
    void load(current.src).then((peaks) => {
      if (mine === token && peaks) draw(canvas, peaks, current);
    });
  };
  run();
  return {
    update(next: WaveParams) {
      current = next;
      run();
    },
    destroy() {
      token++;
    },
  };
}
