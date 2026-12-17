export type Anim = number | { t: number; v: number; ease?: string }[];

export interface EffectRef {
  plugin: string;
  params?: Record<string, Anim>;
  disabled?: boolean;
}

export interface Clip {
  id: string;
  start: number;
  duration: number;
  src?: string;
  text?: { content: string } & Record<string, unknown>;
  shape?: { kind?: string } & Record<string, unknown>;
  color?: string;
  adjust?: boolean;
  in?: number;
  speed?: Anim;
  volume?: Anim;
  transform?: {
    opacity?: Anim;
    scale?: Anim;
    x?: Anim;
    y?: Anim;
    rotation?: Anim;
    fit?: string;
    /** Point that scale and rotation turn around, 0..1 across the picture (0.5 = centre). */
    anchor_x?: Anim;
    anchor_y?: Anim;
    /** Camera shake as a share of the frame width; speed in Hz, tilt in degrees. */
    shake?: Anim;
    shake_speed?: number;
    shake_rotation?: number;
  };
  effects?: EffectRef[];
  transition?: { plugin: string; duration: number };
  muted?: boolean;
  blend?: string;
  animate?: {
    in?: { preset: string; duration: number; amount?: number };
    out?: { preset: string; duration: number; amount?: number };
    loop?: { preset: string; period: number; amount?: number };
  };
  name?: string;
}

export interface Track {
  id: string;
  kind: "video" | "audio";
  name?: string;
  muted?: boolean;
  hidden?: boolean;
  clips: Clip[];
}

export interface Project {
  settings: { width: number; height: number; fps: number; background: string; sample_rate: number };
  tracks: Track[];
  markers?: { t: number; label?: string }[];
}

export interface Issue {
  level: string;
  message: string;
  clip?: string;
}

export interface View {
  path: string;
  name: string;
  duration: number;
  issues: Issue[];
  project: Project;
}

export interface PluginInfo {
  id: string;
  kind: string;
  name?: string;
  description?: string;
  params?: { id: string; label?: string; default: number; min?: number; max?: number }[];
}

export function clipKind(c: Clip): "media" | "text" | "shape" | "color" | "adjust" {
  if (c.text) return "text";
  if (c.color) return "color";
  if (c.adjust) return "adjust";
  if (c.shape) return "shape";
  return "media";
}

export function clipLabel(c: Clip): string {
  if (c.name) return c.name;
  if (c.text) return c.text.content;
  if (c.shape) return `shape ${c.shape.kind ?? "rect"}`;
  if (c.src) return c.src.split(/[\\/]/).pop() ?? c.src;
  if (c.adjust) return "Adjustment";
  return c.color ?? c.id;
}

export function num(a: Anim | undefined, fallback: number): number {
  if (a === undefined) return fallback;
  return typeof a === "number" ? a : (a[0]?.v ?? fallback);
}

export function timecode(t: number, fps: number): string {
  const total = Math.max(0, t);
  const m = Math.floor(total / 60);
  const s = Math.floor(total % 60);
  const f = Math.floor((total % 1) * fps + 1e-6);
  const pad = (n: number, w = 2) => String(n).padStart(w, "0");
  return `${pad(m)}:${pad(s)}:${pad(f)}`;
}
