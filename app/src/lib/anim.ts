// Keyframe maths, the same as crates/fw-core/src/anim.rs, so the inspector
// shows the value the renderer will use at the playhead.
import type { Anim, Clip } from "./types";

export type Key = { t: number; v: number; ease?: string };

export const EASES = ["linear", "in", "out", "in_out", "sine", "circ", "back", "expo", "bounce", "elastic", "hold"] as const;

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
  return (CURVES[name ?? "linear"] ?? ((v: number) => v))(x);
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

/** Every animated path of a clip with its key times (for timeline diamonds). */
export function clipKeyTimes(c: Clip): number[] {
  const all: Anim[] = [c.speed, c.volume, ...Object.values(c.transform ?? {})].filter((a): a is Anim => Array.isArray(a));
  for (const fx of c.effects ?? []) all.push(...Object.values(fx.params ?? {}).filter(Array.isArray));
  const times = new Set<number>();
  for (const a of all) for (const k of keys(a)) times.add(Math.round(k.t * 1000) / 1000);
  return [...times].sort((x, y) => x - y);
}
