import { convertFileSrc } from "@tauri-apps/api/core";
import { api } from "./api";
import { activeWorkspace, focusedPane, useStore } from "../state/store";
import type { Model, Workspace } from "../types";

// Keep in step with src-tauri/src/files.rs.
const IMAGE = ["png", "jpg", "jpeg", "gif", "webp", "bmp", "svg", "ico", "avif", "apng", "jfif"];
const VIDEO = ["mp4", "webm", "mov", "m4v", "ogv", "mkv"];
const AUDIO = ["mp3", "wav", "ogg", "oga", "m4a", "aac", "flac", "opus", "weba"];

export type MediaKind = "image" | "video" | "audio";

export function extOf(path: string): string {
  const m = /\.([^.\\/]+)$/.exec(path);
  return m ? m[1].toLowerCase() : "";
}

export function mediaKind(path: string): MediaKind | null {
  const e = extOf(path);
  if (IMAGE.includes(e)) return "image";
  if (VIDEO.includes(e)) return "video";
  if (AUDIO.includes(e)) return "audio";
  return null;
}

/** URL the UI can load a local file from (the backend must have allowed its folder). */
export function fileUrl(path: string, version?: number): string {
  const u = convertFileSrc(path);
  return version ? `${u}?v=${version}` : u;
}

export function parentDir(path: string): string | null {
  const trimmed = path.replace(/[\\/]+$/, "");
  const i = Math.max(trimmed.lastIndexOf("\\"), trimmed.lastIndexOf("/"));
  if (i < 0) return null;
  const p = trimmed.slice(0, i);
  // "C:" -> "C:\"
  return /^[a-z]:$/i.test(p) ? `${p}\\` : p || null;
}

export function joinPath(dir: string, name: string): string {
  return /[\\/]$/.test(dir) ? dir + name : `${dir}\\${name}`;
}

export function formatSize(n: number): string {
  if (n < 1024) return `${n} B`;
  const units = ["KB", "MB", "GB", "TB"];
  let v = n / 1024;
  let i = 0;
  while (v >= 1024 && i < units.length - 1) {
    v /= 1024;
    i++;
  }
  return `${v < 10 ? v.toFixed(1) : Math.round(v)} ${units[i]}`;
}

/** The explorer's folder for a workspace: the folder it was opened on, else the focused pane's
 * repository root or directory. */
export function explorerRoot(m: Model, ws: Workspace | undefined): string | null {
  if (!ws) return null;
  if (ws.folder) return ws.folder;
  const s = ws.surfaces.find((x) => x.id === ws.active_surface);
  const p = s ? m.panes[s.focused] : undefined;
  return p?.git?.root ?? p?.local_cwd ?? null;
}

/** Pick a folder and open a workspace on it (and show the explorer). */
export async function openFolder() {
  const m = useStore.getState().model;
  const start = explorerRoot(m, activeWorkspace(m)) ?? undefined;
  const dir = await api.pickFolder("Open folder", start);
  if (!dir) return;
  try {
    await api.openFolderWorkspace(dir);
    useStore.getState().set({ filesOpen: true });
  } catch (e) {
    window.alert(String(e));
  }
}

/** Open a file from the explorer or a terminal link: media in the app, the rest in the editor. */
export function openFile(path: string) {
  const near = focusedPane(useStore.getState().model)?.id;
  if (/\.cast$/i.test(path)) return useStore.getState().set({ overlay: "replay", replayPath: path });
  if (mediaKind(path)) return api.mediaOpen(path, near).catch((e) => window.alert(String(e)));
  return api.openFileAt(path, 1, 1, near).catch((e) => window.alert(String(e)));
}
