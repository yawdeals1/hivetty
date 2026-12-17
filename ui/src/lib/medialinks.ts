import type { ILink, ILinkProvider, Terminal } from "@xterm/xterm";
import { api } from "./api";
import { useStore } from "../state/store";
import type { Id } from "../types";
import { agentImagePath, claudeSession, findPastedImage } from "./agentimages";

const EXT = "cast|png|jpe?g|gif|webp|bmp|svg|ico|avif|apng|jfif|mp4|webm|mov|m4v|ogv|mkv|mp3|wav|ogg|oga|m4a|aac|flac|opus|weba";

/**
 * Media file paths in terminal output: Windows absolute (C:\x\a.png, C:/x/a.png), Git Bash
 * (/c/x/a.png), relative (./a.png, shots\a.png, a.png). No spaces; quotes and brackets around
 * the path aren't part of it.
 */
export const MEDIA_PATH = new RegExp(String.raw`(?<![\w.\\/:-])((?:[A-Za-z]:[\\/]|/[a-zA-Z]/|\.{1,2}[\\/]|~[\\/])?(?:[\w.@+-]+[\\/])*[\w.@+-]*\.(?:${EXT}))(?![\w\\/])`, "gi");

/** Absolute Windows path for a match, relative paths resolved against `cwd`. */
export function resolveMediaPath(raw: string, cwd: string | undefined, home?: string): string | null {
  let p = raw;
  const gitBash = /^\/([a-zA-Z])\/(.*)$/.exec(p);
  if (gitBash) return `${gitBash[1].toUpperCase()}:\\${gitBash[2].replace(/\//g, "\\")}`;
  if (/^[A-Za-z]:[\\/]/.test(p)) return p.replace(/\//g, "\\");
  if (/^~[\\/]/.test(p)) {
    if (!home) return null;
    return `${home}\\${p.slice(2).replace(/\//g, "\\")}`;
  }
  if (!cwd) return null;
  p = p.replace(/^\.[\\/]/, "");
  const parts = cwd.replace(/[\\/]+$/, "").split(/[\\/]/);
  for (const seg of p.split(/[\\/]/)) {
    if (seg === "..") parts.length > 1 && parts.pop();
    else if (seg && seg !== ".") parts.push(seg);
  }
  return parts.join("\\");
}

export function mediaFileLinks(term: Terminal, pane: Id): ILinkProvider {
  return {
    provideLinks(y, callback) {
      const line = term.buffer.active.getLine(y - 1)?.translateToString(true) ?? "";
      if (!line.includes(".")) return callback(undefined);
      const links: ILink[] = [];
      for (const m of line.matchAll(MEDIA_PATH)) {
        const raw = m[1];
        const start = (m.index ?? 0) + m[0].indexOf(raw);
        links.push({
          text: raw,
          range: { start: { x: start + 1, y }, end: { x: start + raw.length, y } },
          decorations: { underline: true, pointerCursor: true },
          activate(ev) {
            if (!ev.ctrlKey) return;
            const cwd = useStore.getState().model.panes[pane]?.local_cwd;
            const path = resolveMediaPath(raw, cwd);
            if (!path) return;
            // a terminal recording opens in the replay viewer
            if (/\.cast$/i.test(path)) useStore.getState().set({ overlay: "replay", replayPath: path });
            else api.mediaOpen(path, pane).catch((e) => console.warn("can't open", path, e));
          },
        });
      }
      callback(links.length ? links : undefined);
    },
  };
}

/** `[Image #N]`, how Claude Code shows an image you pasted: Ctrl+click views it (from the
 * session transcript; nothing is saved). */
export function pastedImageLinks(term: Terminal, pane: Id): ILinkProvider {
  return {
    provideLinks(y, callback) {
      const line = term.buffer.active.getLine(y - 1)?.translateToString(true) ?? "";
      if (!line.includes("[Image #")) return callback(undefined);
      const session = claudeSession(useStore.getState().model.panes[pane]);
      if (!session) return callback(undefined);
      const links: ILink[] = [];
      for (const m of line.matchAll(/\[Image #(\d+)\]/g)) {
        const start = m.index ?? 0;
        const n = Number(m[1]);
        links.push({
          text: m[0],
          range: { start: { x: start + 1, y }, end: { x: start + m[0].length, y } },
          decorations: { underline: true, pointerCursor: true },
          activate(ev) {
            if (!ev.ctrlKey) return;
            findPastedImage(session, n)
              .then((img) => img && api.mediaOpen(agentImagePath(session, img.index), pane))
              .catch((e) => console.warn("can't show image", n, e));
          },
        });
      }
      callback(links.length ? links : undefined);
    },
  };
}
