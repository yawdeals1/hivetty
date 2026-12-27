import { lazy, Suspense, useEffect, useState } from "react";

import { listen } from "@tauri-apps/api/event";
import { getCurrentWindow } from "@tauri-apps/api/window";
import { getCurrentWebview } from "@tauri-apps/api/webview";
import { api } from "./lib/api";
import { activeWorkspace, focusedPane, panesOf, useStore } from "./state/store";
import { actionFor, currentBindings, setBindings } from "./lib/keymap";
import { commandActionId, refreshCommands, refreshRecordings, runAction } from "./lib/actions";
import { promptActionId } from "./lib/prompts";
import { disposeMissingPlayers } from "./lib/mediaplayers";
import { applySettings, disposeMissing, flushScrollback, pickTheme, refitAll, settingsFromConfig } from "./lib/terminals";
import { AccessPrompt } from "./components/AccessPrompt";
import { Sidebar } from "./components/Sidebar";
import { TabBar } from "./components/TabBar";
import { SurfaceView } from "./components/PaneTree";
import { NotificationPanel } from "./components/NotificationPanel";
import { FilesPanel } from "./components/FilesPanel";
import { CommandPalette, FindBar, RenameDialog } from "./components/Overlays";
import { UpdateBanner } from "./components/UpdateBanner";
import { BroadcastBar } from "./components/BroadcastBar";
import { exitFullscreen, pageFullscreen } from "./lib/fullscreen";
import { applyUiTheme, pickUiTheme } from "./lib/uithemes";
import { effectiveConfig } from "./lib/termutil";
import type { ConfigState, Id, Info, Model, PaneStatus, UpdateStatus } from "./types";
// Rarely opened: loaded on first use to keep startup lean.
const Settings = lazy(() => import("./components/Settings").then((m) => ({ default: m.Settings })));
const FindInFiles = lazy(() => import("./components/FindInFiles").then((m) => ({ default: m.FindInFiles })));
const AgentBoard = lazy(() => import("./components/AgentBoard").then((m) => ({ default: m.AgentBoard })));
const NewAgentDialog = lazy(() => import("./components/AgentDialogs").then((m) => ({ default: m.NewAgentDialog })));
const RemoveWorktreeDialog = lazy(() => import("./components/AgentDialogs").then((m) => ({ default: m.RemoveWorktreeDialog })));
const PromptPicker = lazy(() => import("./components/Tools").then((m) => ({ default: m.PromptPicker })));
const PromptInputDialog = lazy(() => import("./components/Tools").then((m) => ({ default: m.PromptInputDialog })));
const SavePromptDialog = lazy(() => import("./components/Tools").then((m) => ({ default: m.SavePromptDialog })));
const SearchAllPanes = lazy(() => import("./components/Tools").then((m) => ({ default: m.SearchAllPanes })));
const HistoryPanel = lazy(() => import("./components/Tools").then((m) => ({ default: m.HistoryPanel })));
const ReplayViewer = lazy(() => import("./components/Tools").then((m) => ({ default: m.ReplayViewer })));
const SaveTemplateDialog = lazy(() => import("./components/Templates").then((m) => ({ default: m.SaveTemplateDialog })));
const Welcome = lazy(() => import("./components/Welcome").then((m) => ({ default: m.Welcome })));

const USAGE_POLL_MS = 15_000;
function pollUsage() {
  if (document.hidden) return;
  api.usageSummary().then((u) => useStore.getState().set({ usage: u })).catch(() => {});
}

/** ms after navigation start when the app bundle began executing (startup timing) */
const SCRIPT_START = performance.now();
/** ms after navigation start when the main bundle finished downloading */
function bundleLoadedAt() {
  const r = performance.getEntriesByType("resource").find((e) => /\/assets\/index-.*\.js/.test(e.name)) as PerformanceResourceTiming | undefined;
  return r ? r.responseEnd : -1;
}

const statusTimers = new Map<Id, ReturnType<typeof setTimeout>>();
function showPaneStatus(pane: Id, s: PaneStatus) {
  const { set, paneStatus } = useStore.getState();
  set({ paneStatus: { ...paneStatus, [pane]: s } });
  clearTimeout(statusTimers.get(pane));
  if (s.kind !== "busy") {
    statusTimers.set(
      pane,
      setTimeout(() => {
        const cur = { ...useStore.getState().paneStatus };
        delete cur[pane];
        useStore.getState().set({ paneStatus: cur });
      }, s.kind === "error" ? 8000 : 3000),
    );
  }
}

const SCROLLBACK_FLUSH_MS = 15_000;

let lastConfig: ConfigState | null = null;

function applyConfig(cs: ConfigState) {
  lastConfig = cs;
  const s = useStore.getState();
  s.setConfig(cs);
  // With follow_os_theme, Windows' light mode swaps in the light theme pair.
  const eff = effectiveConfig(cs.config, s.osLight);
  applySettings(settingsFromConfig(eff, cs.builtin_themes));
  const extra: Record<string, string> = {};
  for (const c of cs.config.commands) if (c.keybinding) extra[c.keybinding] = commandActionId({ ...c, source: null });
  for (const p of cs.config.prompts ?? []) if (p.keybinding) extra[p.keybinding] = promptActionId({ ...p, source: null });
  setBindings(cs.config.keybindings, extra);
  // Browser panes intercept these natively (a focused webview never lets keys reach this UI).
  void api.setAppShortcuts(Object.keys(currentBindings()));
  const t = pickTheme(eff, cs.builtin_themes);
  if (t) document.documentElement.style.setProperty("--term-bg", t.background);
  const ui = pickUiTheme(eff.ui_theme, t);
  applyUiTheme(ui);
  getCurrentWindow().setTheme(ui.scheme).catch(() => {});
  void refreshCommands();
}

export default function App() {
  const model = useStore((s) => s.model);
  const sidebarOpen = useStore((s) => s.sidebarOpen);
  const notificationsOpen = useStore((s) => s.notificationsOpen);
  const filesOpen = useStore((s) => s.filesOpen);
  const overlay = useStore((s) => s.overlay);
  const broadcastOpen = useStore((s) => s.broadcast.open);
  const configError = useStore((s) => s.config?.error ?? null);
  const [dismissed, setDismissed] = useState<string | null>(null);
  const ws = activeWorkspace(model);
  const surface = ws?.surfaces.find((s) => s.id === ws.active_surface);
  const focusedCwd = focusedPane(model)?.cwd ?? null;

  useEffect(() => {
    const { setModel, setInfo } = useStore.getState();
    // OS theme first, so the first paint already uses the right theme pair.
    void api
      .osTheme()
      .catch(() => "dark")
      .then((t) => useStore.getState().set({ osLight: t === "light" }))
      .then(() => api.getConfig())
      .then(applyConfig);
    void api.onboardingStatus().then((o) => {
      if (o.first_run && !useStore.getState().overlay) useStore.getState().set({ overlay: "welcome" });
    }).catch(() => {});
    api.getInfo().then(setInfo);
    api.getState().then((m) => {
      setModel(m);
      // startup timing: report once the first real frame is painted
      requestAnimationFrame(() => requestAnimationFrame(() => void api.uiReady(SCRIPT_START, performance.now(), bundleLoadedAt())));
    });
    const win = getCurrentWindow();
    const un = [
      listen<Model>("state", (e) => setModel(e.payload)),
      listen<ConfigState>("config", (e) => applyConfig(e.payload)),
      // Windows switched between light and dark app mode.
      listen<{ light: boolean }>("os-theme", (e) => {
        useStore.getState().set({ osLight: e.payload.light });
        if (lastConfig) applyConfig(lastConfig);
      }),
      listen<Info>("info", (e) => setInfo(e.payload)),
      // A shortcut pressed while a browser pane's webview had focus (forwarded by the backend).
      listen<string>("app-shortcut", (e) => {
        const a = currentBindings()[e.payload];
        if (a) runAction(a);
      }),
      // A page in a browser pane entered/left fullscreen (e.g. a video's fullscreen button).
      listen<{ pane: Id; on: boolean }>("browser-fullscreen", (e) => pageFullscreen(e.payload.pane, e.payload.on)),
      // `hivetty open <folder>` opened a workspace on a folder: show it.
      listen("show-files", () => useStore.getState().set({ filesOpen: true })),
      listen<{ pane: Id; path: string }[]>("recordings", (e) =>
        useStore.getState().set({ recordings: Object.fromEntries(e.payload.map((r) => [r.pane, r.path])) }),
      ),
      // `hivetty open <file>.cast`
      listen<string>("replay", (e) => useStore.getState().set({ overlay: "replay", replayPath: e.payload })),
      listen<UpdateStatus>("update-status", (e) => useStore.getState().set({ update: e.payload })),
      listen<{ pane: Id } & PaneStatus>("pane-status", (e) => showPaneStatus(e.payload.pane, { text: e.payload.text, kind: e.payload.kind })),
      // Files dropped on a terminal: paste their paths (ssh panes upload them first).
      getCurrentWebview().onDragDropEvent((e) => {
        if (e.payload.type !== "drop" || !e.payload.paths.length) return;
        const dpr = window.devicePixelRatio || 1;
        const el = document.elementFromPoint(e.payload.position.x / dpr, e.payload.position.y / dpr);
        const pane = (el?.closest("[data-pane-id]") as HTMLElement | null)?.dataset.paneId ?? focusedPane(useStore.getState().model)?.id;
        if (pane) api.paneDropFiles(pane, e.payload.paths).catch((err) => showPaneStatus(pane, { text: String(err), kind: "error" }));
      }),
      win.onFocusChanged(({ payload }) => {
        api.setAppFocused(payload);
        if (!payload) void flushScrollback();
      }),
      // On close the backend asks for the latest scrollback before it writes the session.
      listen("session-flush", async () => {
        await flushScrollback(true);
        await api.sessionFlushed();
      }),
    ];
    void refreshRecordings();
    const timer = setInterval(() => void flushScrollback(), SCROLLBACK_FLUSH_MS);
    const usageTimer = setInterval(pollUsage, USAGE_POLL_MS);
    setTimeout(pollUsage, 6000);
    // Moving to a monitor with another scale changes cell sizes without resizing any element.
    let dprQuery: MediaQueryList | null = null;
    const onDpr = () => {
      refitAll();
      watchDpr();
    };
    const watchDpr = () => {
      dprQuery?.removeEventListener("change", onDpr);
      dprQuery = window.matchMedia(`(resolution: ${window.devicePixelRatio}dppx)`);
      dprQuery.addEventListener("change", onDpr);
    };
    watchDpr();
    const onKey = (ev: KeyboardEvent) => {
      // Esc leaves a full-screen browser pane (when the app UI, not the page, has focus).
      if (ev.key === "Escape" && useStore.getState().fullscreen && !(ev.target as HTMLElement)?.closest?.("input, textarea")) {
        ev.preventDefault();
        exitFullscreen();
        return;
      }
      const a = actionFor(ev);
      if (!a) return;
      ev.preventDefault();
      ev.stopPropagation();
      runAction(a);
    };
    window.addEventListener("keydown", onKey, true);
    return () => {
      clearInterval(timer);
      clearInterval(usageTimer);
      dprQuery?.removeEventListener("change", onDpr);
      window.removeEventListener("keydown", onKey, true);
      un.forEach((p) => p.then((f) => f()));
    };
  }, []);

  // Leaving the full-screen pane's tab (or closing it) ends fullscreen.
  const fullscreen = useStore((s) => s.fullscreen);
  useEffect(() => {
    const shown = surface ? (surface.zoomed ? [surface.zoomed] : panesOf(surface.root)) : [];
    if (fullscreen && !shown.includes(fullscreen.pane)) exitFullscreen();
  }, [fullscreen, surface]);

  // Project commands depend on where the focused pane is.
  useEffect(() => {
    void refreshCommands();
  }, [focusedCwd]);

  // Dispose terminals for panes that no longer exist.
  useEffect(() => {
    const live = new Set(model.workspaces.flatMap((w) => w.surfaces.flatMap((s) => panesOf(s.root))));
    disposeMissing(live);
    disposeMissingPlayers(live);
  }, [model]);

  // Window title + taskbar attention
  useEffect(() => {
    const unread = model.notifications.filter((n) => !n.read).length;
    const t = ws ? `${unread ? `(${unread}) ` : ""}${ws.name} — Hivetty` : "Hivetty";
    if (document.title !== t) {
      document.title = t;
      getCurrentWindow().setTitle(t).catch(() => {});
    }
  }, [model, ws]);

  return (
    <div
      className={`app ${sidebarOpen ? "" : "no-sidebar"} ${notificationsOpen ? "with-notifs" : ""} ${filesOpen ? "with-files" : ""} ${fullscreen ? "pane-fullscreen" : ""}`}
      style={{ gridTemplateColumns: [sidebarOpen && "var(--sidebar-w)", filesOpen && "var(--files-w)", "minmax(0, 1fr)", notificationsOpen && "var(--notif-w)"].filter(Boolean).join(" ") }}
    >
      {sidebarOpen && <Sidebar />}
      {filesOpen && <FilesPanel />}
      <main className="main">
        {configError && configError !== dismissed && (
          <div className="config-banner" role="alert">
            <span>
              <b>hivetty.json has an error</b> — previous settings kept. {configError}
            </span>
            <button onClick={() => api.configOpen()}>Open file</button>
            <button onClick={() => setDismissed(configError)}>Dismiss</button>
          </div>
        )}
        <UpdateBanner />
        {ws && <TabBar ws={ws} />}
        <div className="surface-host">
          {surface ? (
            <SurfaceView key={surface.id} surface={surface} />
          ) : (
            <div className="empty">
              <p>No workspaces open.</p>
              <button onClick={() => api.newWorkspace()}>New workspace (Ctrl+Shift+N)</button>
            </div>
          )}
          {overlay === "find" && <FindBar />}
          {overlay === "history" && (
            <Suspense fallback={null}>
              <HistoryPanel />
            </Suspense>
          )}
        </div>
        {broadcastOpen && <BroadcastBar />}
      </main>
      {notificationsOpen && <NotificationPanel />}
      {overlay === "palette" && <CommandPalette />}
      {overlay === "rename" && <RenameDialog />}
      <Suspense fallback={null}>
        {overlay === "settings" && <Settings />}
        {overlay === "findFiles" && <FindInFiles />}
        {overlay === "board" && <AgentBoard />}
        {overlay === "newAgent" && <NewAgentDialog />}
        {overlay === "removeWorktree" && <RemoveWorktreeDialog />}
        {overlay === "prompts" && <PromptPicker />}
        {overlay === "promptInput" && <PromptInputDialog />}
        {overlay === "savePrompt" && <SavePromptDialog />}
        {overlay === "searchAll" && <SearchAllPanes />}
        {overlay === "replay" && <ReplayViewer />}
        {overlay === "saveTemplate" && <SaveTemplateDialog />}
        {overlay === "welcome" && <Welcome />}
      </Suspense>
      <AccessPrompt />
      <Announcer />
    </div>
  );
}

/** Screen-reader announcement of the newest notification (visually hidden). */
function Announcer() {
  const latest = useStore((s) => {
    const n = s.model.notifications[s.model.notifications.length - 1];
    return n && !n.read ? n : undefined;
  });
  const wsName = useStore((s) => s.model.workspaces.find((w) => w.id === latest?.workspace)?.name);
  return (
    <div className="sr-only" role="status" aria-live="polite">
      {latest ? `${wsName ?? "Workspace"}: ${latest.title ? `${latest.title}. ` : ""}${latest.body}` : ""}
    </div>
  );
}
