import { convertFileSrc, invoke } from "@tauri-apps/api/core";
import type { PluginInfo, View } from "./types";

/** Base URL of the preview frame server (`?t=seconds`). */
export const frameUrl = convertFileSrc("frame", "fwframe");

export const api = {
  open: (path?: string) => invoke<View | null>("open", { path: path ?? null }),
  project: () => invoke<View>("project"),
  tool: <T = unknown>(name: string, args: Record<string, unknown> = {}) => invoke<T>("tool", { name, args }),
  play: (at: number) => invoke<void>("play", { at }),
  pause: () => invoke<number>("pause"),
  seek: (at: number) => invoke<void>("seek", { at }),
  position: () => invoke<{ t: number; playing: boolean }>("position"),
  pickMedia: () => invoke<string[]>("pick_media"),
  saveDialog: (name: string) => invoke<string | null>("save_dialog", { name }),
  startPath: () => invoke<string | null>("start_path"),
  ffmpegOk: () => invoke<boolean>("ffmpeg_ok"),
  plugins: async () => (await invoke<{ plugins: PluginInfo[] }>("tool", { name: "plugins", args: {} })).plugins,
};
