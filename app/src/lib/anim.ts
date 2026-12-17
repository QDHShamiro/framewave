// Keyframe maths, the same as crates/fw-core/src/anim.rs, so the inspector
// shows the value the renderer will use at the playhead.
import type { Anim, Clip } from "./types";

export type Key = { t: number; v: number; ease?: string };

export const EASES = ["linear", "easy_ease", "in", "out", "in_out", "sine", "circ", "back", "expo", "bounce", "elastic", "hold"] as const;

/** Bezier handles `[x1, y1, x2, y2]`, the same numbers as CSS cubic-bezier. */
export type Handles = [number, number, number, number];

/** After Effects' Easy Ease: both handles at a third, flat at the keys. */
export const EASY_EASE: Handles = [1 / 3, 0, 2 / 3, 1];

const normal = (name: string | undefined) => (name ?? "linear").toLowerCase().replace(/\s+/g, "").replace(/-/g, "_");

/** Reads "bezier(x1,y1,x2,y2)" (also cubic-bezier) like Ease::parse in Rust. */
export function parseBezier(name: string | undefined): Handles | undefined {
  const n = normal(name);
  if (n === "easy_ease" || n === "easy") return EASY_EASE;
  const raw = (name ?? "").toLowerCase().replace(/\s+/g, "");
  const inner = raw.replace(/^(cubic-bezier|cubic_bezier|bezier)/, "").replace(/^[():]+|[():]+$/g, "");
  const parts = inner.split(",");
  if (parts.length !== 4 || parts.some((p) => p === "")) return undefined;
  const v = parts.map(Number) as Handles;
  const ok = v.every(Number.isFinite) && v[0] >= 0 && v[0] <= 1 && v[2] >= 0 && v[2] <= 1;
  return ok ? v : undefined;
}

/** Writes handles the way the core saves them, two decimals. */
export function bezierName(h: Handles): string {
  return `bezier(${h.map((v) => +v.toFixed(2)).join(",")})`;
}

// Handles that look like each named curve, so dragging starts from it.
const LIKE: Record<string, Handles> = {
  linear: [0, 0, 1, 1],
  in: [0.32, 0, 0.67, 0],
  out: [0.33, 1, 0.68, 1],
  in_out: [0.65, 0, 0.35, 1],
  sine: [0.37, 0, 0.63, 1],
  circ: [0, 0.55, 0.45, 1],
  back: [0.34, 1.56, 0.64, 1],
  expo: [0.87, 0, 0.13, 1],
};

/** Handles to start a curve edit from: exact for beziers, close for the rest. */
export function handlesOf(name: string | undefined): Handles {
  return parseBezier(name) ?? LIKE[normal(name)] ?? EASY_EASE;
}

/** True when the curve is exactly a bezier (dragging keeps its shape). */
export function isBezier(name: string | undefined): boolean {
  return parseBezier(name) !== undefined || normal(name) in LIKE;
}

/** Cubic bezier through (0,0) and (1,1): y at time x, same solver as Rust. */
export function bezierAt([x1, y1, x2, y2]: Handles, x: number): number {
  const cx = 3 * x1;
  const bx = 3 * (x2 - x1) - cx;
  const ax = 1 - cx - bx;
  const cy = 3 * y1;
  const by = 3 * (y2 - y1) - cy;
  const ay = 1 - cy - by;
  const fx = (s: number) => ((ax * s + bx) * s + cx) * s;
  const fy = (s: number) => ((ay * s + by) * s + cy) * s;
  let s = x;
  for (let i = 0; i < 8; i++) {
    const e = fx(s) - x;
    if (Math.abs(e) < 1e-7) return fy(s);
    const d = (3 * ax * s + 2 * bx) * s + cx;
    if (Math.abs(d) < 1e-6 || s < 0 || s > 1) break;
    s -= e / d;
  }
  let lo = 0;
  let hi = 1;
  s = x;
  for (let i = 0; i < 50; i++) {
    const v = fx(s);
    if (Math.abs(v - x) < 1e-7) break;
    if (v < x) lo = s;
    else hi = s;
    s = (lo + hi) / 2;
  }
  return fy(s);
}

function bounceOut(x: number): number {
  const n = 7.5625;
  const d = 2.75;
  if (x < 1 / d) return n * x * x;
  if (x < 2 / d) return n * (x -= 1.5 / d) * x + 0.75;
  if (x < 2.5 / d) return n * (x -= 2.25 / d) * x + 0.9375;
  return n * (x -= 2.625 / d) * x + 0.984375;
}

const CURVES: Record<string, (x: number) => number> = {
  in: (x) => x * x * x,
  out: (x) => 1 - (1 - x) ** 3,
  in_out: (x) => (x < 0.5 ? 4 * x * x * x : 1 - (-2 * x + 2) ** 3 / 2),
  hold: () => 0,
  back: (x) => 1 + 2.70158 * (x - 1) ** 3 + 1.70158 * (x - 1) ** 2,
  expo: (x) => (x <= 0 || x >= 1 ? x : x < 0.5 ? 2 ** (20 * x - 10) / 2 : (2 - 2 ** (-20 * x + 10)) / 2),
  bounce: bounceOut,
  elastic: (x) => (x <= 0 || x >= 1 ? x : 2 ** (-10 * x) * Math.sin((x * 10 - 0.75) * ((2 * Math.PI) / 3)) + 1),
  sine: (x) => -(Math.cos(Math.PI * x) - 1) / 2,
  circ: (x) => Math.sqrt(1 - (x - 1) ** 2),
};

export function ease(name: string | undefined, x: number): number {
  x = Math.min(1, Math.max(0, x));
  const curve = CURVES[normal(name)];
  if (curve) return curve(x);
  const h = parseBezier(name);
  return h ? bezierAt(h, x) : x;
}

export function keys(a: Anim | undefined): Key[] {
  return Array.isArray(a) ? a : [];
}

/** Value at `t` seconds from the clip start. */
export function animAt(a: Anim | undefined, t: number, fallback: number): number {
  if (a === undefined) return fallback;
  if (typeof a === "number") return a;
  if (!a.length) return 0;
  if (t <= a[0].t) return a[0].v;
  for (let i = 0; i + 1 < a.length; i++) {
    const k = a[i];
    const n = a[i + 1];
    if (t < n.t) {
      const span = n.t - k.t;
      if (span <= 0) return n.v;
      return k.v + (n.v - k.v) * ease(k.ease, (t - k.t) / span);
    }
  }
  return a[a.length - 1].v;
}

/** The field a path like `transform.x`, `speed` or `effects.0.params.amount` points to. */
export function animOf(c: Clip, path: string): Anim | undefined {
  const p = path.split(".");
  if (p[0] === "transform") return (c.transform as Record<string, Anim> | undefined)?.[p[1]];
  if (p[0] === "effects") return c.effects?.[Number(p[1])]?.params?.[p[p.length - 1]];
  return (c as unknown as Record<string, Anim>)[path];
}

/** Shape fields that take keys (`dash` is a plain list, so names are spelled out). */
const SHAPE_ANIMS = ["width", "height", "radius", "stroke_width", "trim_start", "trim_end", "trim_offset"];

/** Every animated path of a clip with its key times (for timeline diamonds). */
export function clipKeyTimes(c: Clip): number[] {
  const shape = SHAPE_ANIMS.map((f) => c.shape?.[f] as Anim | undefined);
  const all: Anim[] = [c.speed, c.volume, ...Object.values(c.transform ?? {}), ...shape].filter((a): a is Anim => Array.isArray(a));
  for (const fx of c.effects ?? []) all.push(...Object.values(fx.params ?? {}).filter(Array.isArray));
  const times = new Set<number>();
  for (const a of all) for (const k of keys(a)) times.add(Math.round(k.t * 1000) / 1000);
  return [...times].sort((x, y) => x - y);
}
