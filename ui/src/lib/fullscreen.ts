// Full-screen browser panes. The pane is lifted over the whole window with CSS (nothing
// remounts, so the page keeps its state) and the window itself goes fullscreen.
// Two sources, tracked separately: the user (toolbar button / F11) and the page (a video's
// fullscreen button). The pane stays full-screen while either wants it.

import { api } from "./api";
import { focusedPane, useStore } from "../state/store";
import type { Id } from "../types";

const st = () => useStore.getState();

function apply(next: { pane: Id; user: boolean; page: boolean } | null) {
  const prev = st().fullscreen;
  const settled = next && (next.user || next.page) ? next : null;
  st().set({ fullscreen: settled });
  if (!!prev !== !!settled) api.setWindowFullscreen(!!settled).catch(() => {});
}

/** Toolbar button / F11 on a browser pane. */
export function toggleBrowserFullscreen(pane?: Id) {
  const fs = st().fullscreen;
  if (fs) {
    exitFullscreen();
    return;
  }
  const p = pane ? st().model.panes[pane] : focusedPane(st().model);
  if (!p || p.kind.type !== "browser") return;
  apply({ pane: p.id, user: true, page: false });
}

/** The page entered or left document fullscreen. */
export function pageFullscreen(pane: Id, on: boolean) {
  const fs = st().fullscreen;
  if (on) apply({ pane, user: fs?.pane === pane ? fs.user : false, page: true });
  else if (fs?.pane === pane) apply({ ...fs, page: false });
}

/** Leave fullscreen entirely (also takes the page out of document fullscreen). */
export function exitFullscreen() {
  const fs = st().fullscreen;
  if (!fs) return;
  if (fs.page) api.browserExitFullscreen(fs.pane).catch(() => {});
  apply(null);
}
