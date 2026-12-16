import { api } from "./api";
import type { Clip, PluginInfo, Track, View } from "./types";

/** Everything the UI shows. Edits never change it directly: they run a
 *  Framewave tool on the project file, then `reload()` reads the result. */
export const app = $state({
  view: null as View | null,
  t: 0,
  playing: false,
  selected: [] as string[],
  /** Timeline zoom: pixels per second. */
  pps: 80,
  busy: "",
  status: "",
  error: "",
  /** Bumped on every project change so the preview drops cached frames. */
  version: 0,
  plugins: [] as PluginInfo[],
});

export function fps(): number {
  return app.view?.project.settings.fps ?? 30;
}

export function duration(): number {
  return app.view?.duration ?? 0;
}

export function findClip(id: string): { clip: Clip; track: Track } | null {
  for (const track of app.view?.project.tracks ?? []) {
    const clip = track.clips.find((c) => c.id === id);
    if (clip) return { clip, track };
  }
  return null;
}

export function selectedClip(): { clip: Clip; track: Track } | null {
  return app.selected.length === 1 ? findClip(app.selected[0]) : null;
}

function fail(e: unknown) {
  app.error = String(e);
  setTimeout(() => {
    if (app.error === String(e)) app.error = "";
  }, 6000);
}

export async function reload() {
  if (!app.view) return;
  try {
    const v = await api.project();
    app.view = v;
    app.version++;
    // Sound plays from a mix of the old project: restart it on the new one.
    if (app.playing) await api.play(app.t);
    const ids = new Set(v.project.tracks.flatMap((t) => t.clips.map((c) => c.id)));
    app.selected = app.selected.filter((id) => ids.has(id));
  } catch (e) {
    fail(e);
  }
}

export async function open(path?: string) {
  try {
    await stop();
    const v = await api.open(path);
    if (!v) return;
    app.view = v;
    app.t = 0;
    app.selected = [];
    app.version++;
    app.plugins = await api.plugins().catch(() => []);
  } catch (e) {
    fail(e);
  }
}

/** Runs one tool; `label` shows while it works (long AI jobs, export). */
export async function run<T = unknown>(name: string, args: Record<string, unknown> = {}, label = ""): Promise<T | null> {
  if (!app.view) return null;
  if (label) app.busy = label;
  try {
    const out = await api.tool<T>(name, args);
    await reload();
    return out;
  } catch (e) {
    fail(e);
    await reload();
    return null;
  } finally {
    if (label) app.busy = "";
  }
}

// --- playback --------------------------------------------------------------

export async function play() {
  if (!app.view || app.playing) return;
  if (app.t >= duration() - 0.01) app.t = 0;
  await api.play(app.t);
  app.playing = true;
}

export async function stop() {
  if (!app.playing) return;
  app.playing = false;
  app.t = await api.pause();
}

export async function toggle() {
  if (app.playing) await stop();
  else await play();
}

export async function seek(t: number) {
  const end = duration();
  t = Math.max(0, Math.min(end, t));
  if (app.playing) {
    await api.play(t);
  } else {
    await api.seek(t);
  }
  app.t = t;
}

/** Called every animation frame while playing. */
export async function tick() {
  if (!app.playing) return;
  const p = await api.position();
  if (!app.playing) return;
  app.t = p.t;
  if (p.t >= duration()) {
    app.playing = false;
    app.t = await api.pause();
    app.t = Math.min(app.t, duration());
  }
}

// --- edits -------------------------------------------------------------------

export async function split() {
  const at = app.t;
  const under = (app.selected.length ? app.selected : [])
    .map(findClip)
    .filter((f): f is { clip: Clip; track: Track } => !!f && f.clip.start < at && f.clip.start + f.clip.duration > at);
  if (app.selected.length && under.length) {
    for (const { clip } of under) await run("split", { at, clip: clip.id });
  } else {
    await run("split", { at });
  }
}

export async function remove(ripple: boolean) {
  if (!app.selected.length) return;
  const clips = [...app.selected];
  app.selected = [];
  await run("delete", { clips, ripple });
}

export const undo = () => run("undo");
export const redo = () => run("redo");

export async function addMedia(paths?: string[]) {
  const files = paths ?? (await api.pickMedia());
  if (!app.view) {
    if (files[0]) await open(files[0]);
    files.shift();
  }
  for (const media of files) await run("add", { media }, "Adding media…");
}

export async function exportVideo() {
  if (!app.view) return;
  const base = app.view.name.replace(/\.fw\.json$|\.json$/, "");
  const out = await api.saveDialog(`${base}.mp4`);
  if (!out) return;
  await stop();
  const r = await run<{ realtime?: number; duration?: number; output?: string }>("render", { out }, "Exporting…");
  if (r) app.status = `Exported ${r.duration?.toFixed(1) ?? "?"} s at ${r.realtime?.toFixed(1) ?? "?"}× realtime`;
}
