import { create } from "zustand";
import { parseAgentImagePath } from "../lib/agentimages";
import type { UsageSummary } from "../types";
import type { ConfigState, CustomCommand, Id, Info, Model, Pane, PaneStatus, Prompt, Surface, UpdateStatus, Workspace } from "../types";

export type Overlay = null | "palette" | "prompts" | "promptInput" | "savePrompt" | "rename" | "find" | "searchAll" | "history" | "replay" | "settings" | "findFiles" | "board" | "newAgent" | "removeWorktree" | "saveTemplate" | "welcome";

interface UiState {
  model: Model;
  info: Info | null;
  config: ConfigState | null;
  /** user + project custom commands for the focused pane (refreshed when the palette opens) */
  commands: CustomCommand[];
  /** user + project prompts for the focused pane */
  prompts: Prompt[];
  /** pending {input} questions while inserting a prompt */
  promptInput: { questions: string[]; resolve: (answers: string[] | null) => void } | null;
  /** text to save as a new prompt (from a selection) */
  savePromptText: string;
  /** panes being recorded → their .cast file */
  recordings: Record<Id, string>;
  /** recording open in the replay viewer */
  replayPath: string | null;
  /** pane whose command history is shown (null: the focused one) */
  historyPane: Id | null;
  sidebarOpen: boolean;
  notificationsOpen: boolean;
  /** file explorer panel */
  filesOpen: boolean;
  /** Settings section to open next (e.g. "accounts" from the workspace menu) */
  settingsSection: import("../components/Settings").Section | null;
  overlay: Overlay;
  fontSize: number;
  flashPane: Id | null;
  /** A dropdown/context menu is open (native browser webviews must hide). */
  menuOpen: boolean;
  /** A program is asking for a click (see AccessPrompt). */
  asking: boolean;
  /** transient per-pane status lines (uploads) */
  paneStatus: Record<Id, PaneStatus>;
  update: UpdateStatus | null;
  /** download progress 0..1 while an update downloads */
  updateProgress: number | null;
  /** A browser pane shown full-screen: by the user (button/F11) and/or by the page (video). */
  fullscreen: { pane: Id; user: boolean; page: boolean } | null;
  /** token usage per pane and account (polled) */
  usage: UsageSummary | null;
  /** broadcast input bar: open, and the panes it types into */
  broadcast: { open: boolean; panes: Id[] };
  /** "New agent workspace" dialog: the folder whose repository to branch */
  newAgentDir: string | null;
  /** "Remove worktree" dialog: its workspace */
  removeWorktree: Id | null;
  /** Windows is in light app mode (for follow_os_theme) */
  osLight: boolean;
  setModel: (m: Model) => void;
  setInfo: (i: Info) => void;
  setConfig: (c: ConfigState) => void;
  set: (p: Partial<UiState>) => void;
}

export const useStore = create<UiState>((set) => ({
  model: { workspaces: [], active_workspace: null, panes: {}, notifications: [] },
  info: null,
  config: null,
  commands: [],
  prompts: [],
  promptInput: null,
  savePromptText: "",
  recordings: {},
  replayPath: null,
  historyPane: null,
  sidebarOpen: true,
  notificationsOpen: false,
  filesOpen: readFlag("hivetty.filesOpen"),
  settingsSection: null,
  overlay: null,
  fontSize: 14,
  flashPane: null,
  menuOpen: false,
  asking: false,
  paneStatus: {},
  update: null,
  updateProgress: null,
  fullscreen: null,
  usage: null,
  broadcast: { open: false, panes: [] },
  newAgentDir: null,
  removeWorktree: null,
  osLight: false,
  setModel: (model) => set({ model }),
  setInfo: (info) => set({ info }),
  setConfig: (config) => set({ config, fontSize: config.config.font.size }),
  set: (p) => set(p),
}));

function readFlag(key: string): boolean {
  try {
    return localStorage.getItem(key) === "1";
  } catch {
    return false;
  }
}

// Remember whether the file explorer was open.
useStore.subscribe((s, prev) => {
  if (s.filesOpen === prev.filesOpen) return;
  try {
    localStorage.setItem("hivetty.filesOpen", s.filesOpen ? "1" : "0");
  } catch {
    /* storage unavailable */
  }
});

export function activeWorkspace(m: Model): Workspace | undefined {
  return m.workspaces.find((w) => w.id === m.active_workspace);
}

export function activeSurface(m: Model): Surface | undefined {
  const w = activeWorkspace(m);
  return w?.surfaces.find((s) => s.id === w.active_surface);
}

export function focusedPane(m: Model): Pane | undefined {
  const s = activeSurface(m);
  return s ? m.panes[s.focused] : undefined;
}

export function panesOf(node: Surface["root"]): Id[] {
  return node.type === "leaf" ? [node.pane] : [...panesOf(node.a), ...panesOf(node.b)];
}

export function workspaceUnread(m: Model, ws: Id): number {
  return m.notifications.filter((n) => n.workspace === ws && !n.read).length;
}

export function surfaceTitle(m: Model, s: Surface): string {
  if (s.title) return s.title;
  const p = m.panes[s.focused];
  return paneLabel(p) ?? "Terminal";
}

export function paneLabel(p?: Pane): string | undefined {
  if (!p) return undefined;
  if (p.title) return p.title;
  if (p.kind.type === "browser") return p.kind.url;
  if (p.kind.type === "media") return parseAgentImagePath(p.kind.path) ? "Claude image" : basename(p.kind.path);
  if (p.kind.type === "diff") return `Changes · ${basename(p.kind.root)}`;
  if (p.cwd) return basename(p.cwd);
  return p.kind.profile;
}

export function basename(path: string): string {
  const parts = path.replace(/[\\/]+$/, "").split(/[\\/]/);
  return parts[parts.length - 1] || path;
}

export function shortPath(path: string): string {
  return path.replace(/^C:\\Users\\[^\\]+/i, "~");
}
