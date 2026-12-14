import type { Id } from "../types";

/** Video / audio elements that outlive their pane's React view.
 *
 * Only the active workspace (and tab) is rendered, so switching away used to unmount a media
 * pane and throw its <video> away: coming back started it over from zero. The element lives here
 * instead, keyed by pane, and is parked in a hidden holder while its pane isn't shown. It stays
 * in the document, so it keeps playing (and keeps its position) until the pane is closed. */
interface Player {
  el: HTMLMediaElement;
  kind: "video" | "audio";
  src: string;
}

const players = new Map<Id, Player>();
let parking: HTMLDivElement | null = null;

function park(): HTMLDivElement {
  if (!parking) {
    parking = document.createElement("div");
    parking.setAttribute("aria-hidden", "true");
    parking.style.cssText = "position:fixed;left:-10000px;top:0;width:1px;height:1px;overflow:hidden;pointer-events:none;";
    document.body.appendChild(parking);
  }
  return parking;
}

/** The pane's player, showing `src` (created on first use; a new src only when the file changed). */
export function mountPlayer(pane: Id, kind: "video" | "audio", src: string, container: HTMLElement): HTMLMediaElement {
  let p = players.get(pane);
  if (p && p.kind !== kind) {
    disposePlayer(pane);
    p = undefined;
  }
  if (!p) {
    const el = document.createElement(kind);
    el.controls = true;
    el.preload = "metadata";
    p = { el, kind, src: "" };
    players.set(pane, p);
  }
  // a remounted view starts without the "?v=<mtime>" reload marker: same file, don't restart it
  const sameFile = !src.includes("?v=") && p.src.split("?v=")[0] === src;
  if (p.src !== src && !sameFile) {
    p.src = src;
    p.el.src = src;
  }
  // appendChild moves the element without it ever leaving the document: playback carries on
  if (p.el.parentElement !== container) container.appendChild(p.el);
  return p.el;
}

/** The pane's view went away (other workspace or tab): keep the player running out of sight. */
export function parkPlayer(pane: Id, container: HTMLElement) {
  const p = players.get(pane);
  // only if it's still in this view (a newer view of the same pane may already have it)
  if (p && p.el.parentElement === container) park().appendChild(p.el);
}

export function disposePlayer(pane: Id) {
  const p = players.get(pane);
  if (!p) return;
  players.delete(pane);
  p.el.pause();
  p.el.removeAttribute("src");
  p.el.load(); // releases the file
  p.el.remove();
}

/** Drop players whose panes no longer exist (or no longer show video / audio). */
export function disposeMissingPlayers(live: Set<Id>) {
  for (const pane of [...players.keys()]) if (!live.has(pane)) disposePlayer(pane);
}
