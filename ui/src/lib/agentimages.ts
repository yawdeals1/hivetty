import { useEffect, useState } from "react";
import { api } from "./api";
import type { AgentImage, Pane } from "../types";

/** Media panes show transcript images under this pseudo-path (src-tauri/src/files.rs). */
export const AGENT_IMAGE = "agent-image://";

export function agentImagePath(session: string, index: number): string {
  return `${AGENT_IMAGE}claude/${session}/${index}`;
}

export function parseAgentImagePath(path: string): { session: string; index: number } | null {
  const m = /^agent-image:\/\/claude\/([\w-]+)\/(\d+)$/.exec(path);
  return m ? { session: m[1], index: Number(m[2]) } : null;
}

/** The Claude Code session running (or last run) in a pane, if Hivetty knows it. */
export function claudeSession(pane: Pane | undefined): string | undefined {
  return pane?.agent?.agent === "claude" ? pane.agent.session_id : undefined;
}

// ---- image data: decoded once into blob URLs, kept in memory only ----

const MAX_URLS = 120;
const urls = new Map<string, Promise<string>>();

export function agentImageUrl(session: string, index: number): Promise<string> {
  const key = `${session}/${index}`;
  let u = urls.get(key);
  if (u) {
    // refresh LRU position
    urls.delete(key);
    urls.set(key, u);
    return u;
  }
  u = api.agentImage(session, index).then(({ media_type, data }) => {
    const bin = atob(data);
    const bytes = new Uint8Array(bin.length);
    for (let i = 0; i < bin.length; i++) bytes[i] = bin.charCodeAt(i);
    return URL.createObjectURL(new Blob([bytes], { type: media_type }));
  });
  u.catch(() => urls.delete(key));
  urls.set(key, u);
  while (urls.size > MAX_URLS) {
    const [oldest, p] = urls.entries().next().value!;
    urls.delete(oldest);
    p.then((x) => URL.revokeObjectURL(x)).catch(() => {});
  }
  return u;
}

/** Put an image on the clipboard as PNG (what most apps accept). */
export async function copyAgentImage(session: string, index: number): Promise<void> {
  const url = await agentImageUrl(session, index);
  let blob = await (await fetch(url)).blob();
  if (blob.type !== "image/png") {
    const img = new Image();
    img.src = url;
    await img.decode();
    const c = document.createElement("canvas");
    c.width = img.naturalWidth;
    c.height = img.naturalHeight;
    c.getContext("2d")!.drawImage(img, 0, 0);
    blob = await new Promise<Blob>((res, rej) => c.toBlob((b) => (b ? res(b) : rej(new Error("encode failed"))), "image/png"));
  }
  await navigator.clipboard.write([new ClipboardItem({ "image/png": blob })]);
}

// ---- the image list, polled while anything shows it (one poll per session) ----

const POLL_MS = 1500;

type Watch = { list: AgentImage[]; loaded: boolean; subs: Set<() => void>; timer: number };
const watches = new Map<string, Watch>();

function poll(session: string, w: Watch) {
  if (document.hidden && w.loaded) return;
  api
    .agentImages(session)
    .then((list) => {
      if (w.loaded && list.length === w.list.length) return;
      w.list = list;
      w.loaded = true;
      w.subs.forEach((f) => f());
    })
    .catch(() => {});
}

/** All images in a Claude Code session so far, updated as new ones arrive. `null` until loaded. */
export function useAgentImages(session: string | undefined): AgentImage[] | null {
  const [, bump] = useState(0);
  useEffect(() => {
    if (!session) return;
    let w = watches.get(session);
    if (!w) {
      const nw: Watch = { list: [], loaded: false, subs: new Set(), timer: 0 };
      nw.timer = window.setInterval(() => poll(session, nw), POLL_MS);
      poll(session, nw);
      watches.set(session, nw);
      w = nw;
    }
    const watch = w;
    const sub = () => bump((n) => n + 1);
    watch.subs.add(sub);
    return () => {
      watch.subs.delete(sub);
      if (watch.subs.size === 0) {
        clearInterval(watch.timer);
        watches.delete(session);
      }
    };
  }, [session]);
  if (!session) return null;
  const w = watches.get(session);
  return w?.loaded ? w.list : null;
}

/** The image a `[Image #N]` placeholder refers to. */
export async function findPastedImage(session: string, n: number): Promise<AgentImage | undefined> {
  const list = await api.agentImages(session);
  return [...list].reverse().find((i) => i.source === "pasted" && i.label === `Image #${n}`);
}
