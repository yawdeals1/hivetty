import { api } from "./api";
import { activeSurface, activeWorkspace, focusedPane, useStore } from "../state/store";
import { clearScrollback, setFontSize, terminalEntry } from "./terminals";
import { adjacentCommand, commandsOf, outputText, revealCommand } from "./marks";
import { insertPrompt, promptActionId } from "./prompts";
import { toggleBrowserFullscreen } from "./fullscreen";
import { openFolder } from "./files";
import type { CustomCommand, Dir } from "../types";
import { openBroadcast, openDiff, openNewAgent, openRemoveWorktree } from "./agents";

export interface Action {
  id: string;
  title: string;
  /** secondary text in the palette */
  detail?: string;
  run: () => void | Promise<unknown>;
}

const st = () => useStore.getState();

function moveSurface(delta: number) {
  const w = activeWorkspace(st().model);
  if (!w) return;
  const i = w.surfaces.findIndex((s) => s.id === w.active_surface);
  const to = i + delta;
  if (i < 0 || to < 0 || to >= w.surfaces.length) return;
  return api.moveSurface(w.id, w.active_surface, to);
}

function moveWorkspace(delta: number) {
  const m = st().model;
  const i = m.workspaces.findIndex((w) => w.id === m.active_workspace);
  const to = i + delta;
  if (i < 0 || to < 0 || to >= m.workspaces.length) return;
  return api.moveWorkspace(m.workspaces[i].id, to);
}

let fontSave: ReturnType<typeof setTimeout> | undefined;
function font(delta: number | null) {
  const size = delta === null ? 14 : Math.min(32, Math.max(8, st().fontSize + delta));
  st().set({ fontSize: size });
  setFontSize(size);
  // Persist to hivetty.json, debounced so holding Ctrl+= doesn't rewrite the file per step.
  clearTimeout(fontSave);
  fontSave = setTimeout(() => void api.configSet(["font", "size"], delta === null ? undefined : size).catch(() => {}), 400);
}

export const commandActionId = (c: CustomCommand) => `command.${c.source ?? "user"}.${c.name}`;

const targetLabel: Record<string, string> = {
  current: "in this pane",
  "split-right": "split right",
  "split-down": "split down",
  tab: "new tab",
  workspace: "new workspace",
};

export function runCustomCommand(c: CustomCommand) {
  const pane = focusedPane(st().model)?.id;
  return api.runCommand(c, pane);
}

/** Re-read user + project commands for the focused pane. */
export async function refreshCommands() {
  const pane = focusedPane(st().model)?.id;
  try {
    const l = await api.projectCommands(pane);
    st().set({ commands: l.commands, prompts: l.prompts ?? [] });
  } catch {
    /* keep previous */
  }
}

function flash() {
  const p = focusedPane(st().model);
  if (!p) return;
  st().set({ flashPane: p.id });
  setTimeout(() => st().set({ flashPane: null }), 600);
}

/** The focused terminal's xterm, if the focused pane is a terminal. */
function focusedTerm() {
  const p = focusedPane(st().model);
  if (!p || p.kind.type !== "terminal") return undefined;
  const e = terminalEntry(p.id);
  return e ? { pane: p.id, term: e.term } : undefined;
}

function jumpCommand(dir: -1 | 1) {
  const t = focusedTerm();
  if (!t) return;
  const c = adjacentCommand(t.term, dir);
  if (c) revealCommand(t.term, c, false);
  else if (dir > 0) t.term.scrollToBottom();
}

async function copyLastOutput() {
  const t = focusedTerm();
  if (!t) return;
  const cmds = commandsOf(t.term);
  const last = cmds[cmds.length - 1];
  if (!last) return flashStatus(t.pane, "No commands yet (needs Hivetty shell integration: PowerShell, or bash in WSL)", "error");
  await navigator.clipboard.writeText(outputText(t.term, last));
  flashStatus(t.pane, `Copied the output of: ${last.command || "last command"}`, "done");
}

function flashStatus(pane: string, text: string, kind: "done" | "error") {
  const cur = st().paneStatus;
  st().set({ paneStatus: { ...cur, [pane]: { text, kind } } });
  setTimeout(() => {
    const next = { ...st().paneStatus };
    if (next[pane]?.text === text) delete next[pane];
    st().set({ paneStatus: next });
  }, 3000);
}

export async function toggleRecording(paneId?: string) {
  const pane = paneId ?? focusedPane(st().model)?.id;
  if (!pane) return;
  try {
    if (st().recordings[pane]) {
      const path = await api.recordStop(pane);
      flashStatus(pane, `Recording saved: ${path}`, "done");
    } else {
      const path = await api.recordStart(pane);
      flashStatus(pane, `Recording to ${path}`, "done");
    }
    await refreshRecordings();
  } catch (e) {
    flashStatus(pane, String(e), "error");
  }
}

export async function refreshRecordings() {
  const list = await api.recordList().catch(() => []);
  st().set({ recordings: Object.fromEntries(list.map((r) => [r.pane, r.path])) });
}

export async function replayRecording(path?: string) {
  const p = path ?? (await api.recordPick());
  if (p) st().set({ overlay: "replay", replayPath: p });
}

const dirs: [Dir, string][] = [
  ["left", "Left"],
  ["right", "Right"],
  ["up", "Up"],
  ["down", "Down"],
];

export function buildActions(): Action[] {
  const list: Action[] = [
    { id: "workspace.new", title: "New Workspace", run: () => api.newWorkspace() },
    {
      id: "workspace.ssh",
      title: "New SSH Workspace…",
      detail: "ssh user@host",
      run: () => {
        const host = window.prompt("SSH destination (user@host, host:port or an ~/.ssh/config alias)", "");
        if (host && host.trim()) return api.newSshWorkspace(host.trim()).catch((e) => window.alert(String(e)));
      },
    },
    { id: "surface.new", title: "New Tab", run: () => api.newSurface() },
    { id: "pane.close", title: "Close Pane", run: () => { const p = focusedPane(st().model); if (p) return api.closePane(p.id); } },
    { id: "pane.splitRight", title: "Split Right", run: () => api.split("right") },
    { id: "pane.splitDown", title: "Split Down", run: () => api.split("down") },
    { id: "pane.zoom", title: "Toggle Pane Zoom", run: () => api.toggleZoom() },
    { id: "browser.fullscreen", title: "Toggle Browser Fullscreen", run: () => toggleBrowserFullscreen() },
    { id: "pane.flash", title: "Flash Focused Pane", run: flash },
    { id: "pane.equalize", title: "Equalize Splits", run: () => api.equalize() },
    ...dirs.map(([d, n]) => ({ id: `pane.focus${n}`, title: `Focus Pane ${n}`, run: () => api.focusDir(d) })),
    ...dirs.map(([d, n]) => ({ id: `pane.resize${n}`, title: `Resize Pane ${n}`, run: () => api.resizePane(d) })),
    { id: "surface.next", title: "Next Tab", run: () => api.cycleSurface(1) },
    { id: "surface.prev", title: "Previous Tab", run: () => api.cycleSurface(-1) },
    {
      id: "surface.close",
      title: "Close Tab",
      run: () => {
        const w = activeWorkspace(st().model);
        const s = activeSurface(st().model);
        if (w && s) return api.closeSurface(w.id, s.id);
      },
    },
    { id: "surface.moveLeft", title: "Move Tab Left", run: () => moveSurface(-1) },
    { id: "surface.moveRight", title: "Move Tab Right", run: () => moveSurface(1) },
    { id: "workspace.moveUp", title: "Move Workspace Up", run: () => moveWorkspace(-1) },
    { id: "workspace.moveDown", title: "Move Workspace Down", run: () => moveWorkspace(1) },
    { id: "workspace.next", title: "Next Workspace", run: () => api.cycleWorkspace(1) },
    { id: "workspace.prev", title: "Previous Workspace", run: () => api.cycleWorkspace(-1) },
    { id: "workspace.rename", title: "Rename Workspace", run: () => st().set({ overlay: "rename" }) },
    {
      id: "workspace.close",
      title: "Close Workspace",
      run: () => {
        const w = activeWorkspace(st().model);
        if (w) return api.closeWorkspace(w.id);
      },
    },
    { id: "workspace.gotoLast", title: "Go to Last Workspace", run: () => api.activateWorkspaceIndex(-1) },
    { id: "surface.gotoLast", title: "Go to Last Tab", run: () => gotoSurface(-1) },
    { id: "palette.open", title: "Command Palette", run: () => st().set({ overlay: "palette" }) },
    { id: "notifications.toggle", title: "Toggle Notifications Panel", run: () => st().set({ notificationsOpen: !st().notificationsOpen }) },
    { id: "notifications.jumpUnread", title: "Jump to Latest Unread", run: () => api.jumpLatestUnread() },
    { id: "notifications.markAllRead", title: "Mark All Notifications Read", run: () => api.markAllRead() },
    { id: "notifications.clear", title: "Clear All Notifications", run: () => api.clearNotifications() },
    { id: "sidebar.toggle", title: "Toggle Sidebar", run: () => st().set({ sidebarOpen: !st().sidebarOpen }) },
    { id: "files.toggle", title: "Toggle File Explorer", run: () => st().set({ filesOpen: !st().filesOpen }) },
    { id: "folder.open", title: "Open Folder…", detail: "new workspace in a folder", run: () => openFolder() },
    { id: "template.save", title: "Save Workspace as Template…", detail: "tabs, splits, commands and URLs, to reuse on any folder", run: () => st().set({ overlay: "saveTemplate" }) },
    { id: "template.manage", title: "Manage Workspace Templates", detail: "Settings → Templates", run: () => st().set({ overlay: "settings", settingsSection: "templates" }) },
    {
      id: "workspace.toggleMute",
      title: activeWorkspace(st().model)?.muted ? "Unmute This Workspace" : "Mute This Workspace",
      detail: "no chimes or Windows notifications from it",
      run: () => {
        const w = activeWorkspace(st().model);
        if (w) return api.updateWorkspace(w.id, { muted: !w.muted });
      },
    },
    { id: "notifications.settings", title: "Notification Settings", detail: "chimes, Windows notifications, quiet hours", run: () => st().set({ overlay: "settings", settingsSection: "notifications" }) },
    { id: "welcome.open", title: "Welcome & Setup", detail: "agent notification hooks, PATH, shortcuts", run: () => st().set({ overlay: "welcome" }) },
    { id: "find.open", title: "Find in Terminal", run: () => st().set({ overlay: "find" }) },
    { id: "findFiles.open", title: "Find in Files", run: () => st().set({ overlay: "findFiles" }) },
    { id: "settings.open", title: "Settings", run: () => st().set({ overlay: "settings" }) },
    { id: "settings.openFile", title: "Open Settings File (hivetty.json)", run: () => api.configOpen() },
    { id: "session.save", title: "Save Session Now", run: () => api.sessionSave() },
    {
      id: "agent.resume",
      title: "Resume Agent Session in This Pane",
      run: () => {
        const p = focusedPane(st().model);
        if (p?.agent) return api.resumeAgent(p.id);
      },
    },
    { id: "agents.board", title: "Agent Status Board", detail: "every agent: state, branch, last message, usage", run: () => st().set({ overlay: st().overlay === "board" ? null : "board" }) },
    { id: "agents.newWorkspace", title: "New Agent Workspace…", detail: "git worktree + branch + claude/codex", run: () => openNewAgent() },
    {
      id: "agents.removeWorktree",
      title: "Remove This Agent Worktree…",
      run: () => {
        const w = activeWorkspace(st().model);
        if (w?.worktree) openRemoveWorktree(w.id);
      },
    },
    { id: "diff.open", title: "Review Changes (Diff Pane)", detail: "working-tree diff: stage, revert, send to agent", run: () => openDiff(undefined, focusedPane(st().model)?.id) },
    {
      id: "broadcast.toggle",
      title: "Broadcast Input to Panes",
      detail: "type once, send to several terminals",
      run: () => (st().broadcast.open ? st().set({ broadcast: { ...st().broadcast, open: false } }) : openBroadcast()),
    },
    {
      id: "agents.allow",
      title: "Review Agent Permission Prompt",
      detail: "see what the waiting session asks for, and allow or deny it",
      // Shows the command first: approving one you can't see is how the wrong one gets approved.
      run: () => {
        if (waitingPane()) st().set({ overlay: "board" });
      },
    },
    {
      id: "agents.deny",
      title: "Decline Agent Permission Prompt",
      run: () => {
        const p = waitingPane();
        const pane = p ? st().model.panes[p] : undefined;
        const prompt = pane?.requests?.[0]?.id ?? pane?.status?.prompt;
        if (p && prompt) return api.agentAnswer(p, prompt, "deny");
      },
    },
    { id: "prompts.open", title: "Insert Prompt…", detail: "saved prompts and task templates", run: () => st().set({ overlay: "prompts" }) },
    {
      id: "prompts.saveSelection",
      title: "Save Selection as Prompt…",
      run: () => {
        const t = focusedTerm();
        st().set({ overlay: "savePrompt", savePromptText: t?.term.getSelection() ?? "" });
      },
    },
    { id: "prompts.manage", title: "Manage Prompts", detail: "Settings → Prompts", run: () => st().set({ overlay: "settings", settingsSection: "prompts" }) },
    { id: "searchAll.open", title: "Search All Panes", detail: "scrollback of every terminal", run: () => st().set({ overlay: "searchAll" }) },
    { id: "history.open", title: "Command History", detail: "this pane's commands: output, exit code, time", run: () => st().set({ overlay: st().overlay === "history" ? null : "history", historyPane: null }) },
    { id: "history.prev", title: "Scroll to Previous Command", run: () => jumpCommand(-1) },
    { id: "history.next", title: "Scroll to Next Command", run: () => jumpCommand(1) },
    { id: "history.copyLast", title: "Copy Last Command's Output", run: () => copyLastOutput() },
    {
      id: "record.toggle",
      title: st().recordings[focusedPane(st().model)?.id ?? ""] ? "Stop Recording This Pane" : "Start Recording This Pane",
      detail: "asciicast (.cast) of the output, to share or replay",
      run: () => toggleRecording(),
    },
    { id: "record.replay", title: "Replay a Recording…", detail: ".cast file", run: () => replayRecording() },
    { id: "record.folder", title: "Open Recordings Folder", run: async () => api.openPath(await api.recordDir()) },
    { id: "terminal.clear", title: "Clear Scrollback", run: () => { const p = focusedPane(st().model); if (p) clearScrollback(p.id); } },
    { id: "font.increase", title: "Increase Font Size", run: () => font(1) },
    { id: "font.decrease", title: "Decrease Font Size", run: () => font(-1) },
    { id: "font.reset", title: "Reset Font Size", run: () => font(null) },
  ];
  for (let i = 1; i <= 8; i++) {
    list.push({ id: `workspace.goto${i}`, title: `Go to Workspace ${i}`, run: () => api.activateWorkspaceIndex(i - 1) });
    list.push({ id: `surface.goto${i}`, title: `Go to Tab ${i}`, run: () => gotoSurface(i - 1) });
  }
  for (const c of st().commands) {
    list.push({
      id: commandActionId(c),
      title: `Run: ${c.name}`,
      detail: `${c.command} · ${targetLabel[c.target] ?? c.target}`,
      run: () => runCustomCommand(c),
    });
  }
  for (const p of st().prompts) {
    list.push({
      id: promptActionId(p),
      title: `Prompt: ${p.name}`,
      detail: p.description || p.text.split("\n")[0].slice(0, 80),
      run: () => insertPrompt(p),
    });
  }
  for (const t of st().config?.config.templates ?? []) {
    list.push({
      id: `template.apply.${t.name}`,
      title: `New Workspace from Template: ${t.name}`,
      detail: "pick a folder",
      run: () => import("../components/Templates").then((m) => m.applyTemplate(t)),
    });
  }
  for (const p of st().info?.profiles ?? []) {
    list.push({ id: `profile.workspace.${p.id}`, title: `New Workspace: ${p.name}`, run: () => api.newWorkspace({ profile: p.id }) });
    list.push({ id: `profile.tab.${p.id}`, title: `New Tab: ${p.name}`, run: () => api.newSurface({ profile: p.id }) });
    list.push({ id: `profile.split.${p.id}`, title: `Split Right: ${p.name}`, run: () => api.split("right", { profile: p.id }) });
  }
  return list;
}

/** The pane whose agent asked for permission most recently. */
function waitingPane() {
  const m = st().model;
  const waiting = Object.values(m.panes).filter((p) => p.status?.state === "waiting");
  waiting.sort((a, b) => (b.status?.since ?? 0) - (a.status?.since ?? 0));
  return waiting[0]?.id;
}

function gotoSurface(index: number) {
  const w = activeWorkspace(st().model);
  if (!w || w.surfaces.length === 0) return;
  const s = index < 0 ? w.surfaces[w.surfaces.length - 1] : w.surfaces[Math.min(index, w.surfaces.length - 1)];
  return api.activateSurface(w.id, s.id);
}

export function runAction(id: string) {
  const a = buildActions().find((x) => x.id === id);
  if (a) void a.run();
}

/** Simple subsequence fuzzy score; higher is better, -1 = no match. */
export function fuzzyScore(query: string, text: string): number {
  const q = query.toLowerCase();
  const t = text.toLowerCase();
  if (!q) return 0;
  let ti = 0;
  let score = 0;
  let streak = 0;
  for (const ch of q) {
    const idx = t.indexOf(ch, ti);
    if (idx < 0) return -1;
    streak = idx === ti ? streak + 1 : 0;
    score += 1 + streak * 2 + (idx === 0 || t[idx - 1] === " " ? 3 : 0);
    ti = idx + 1;
  }
  return score - t.length * 0.01;
}
