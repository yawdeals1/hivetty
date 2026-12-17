// Helpers shared by the agent board, attention menu, sidebar, diff pane and broadcast bar.
import { api } from "./api";
import { activeWorkspace, focusedPane, panesOf, paneLabel, useStore } from "../state/store";
import type { AgentState, Id, Model, Pane, Tokens, Workspace } from "../types";

export const AGENT_LABELS: Record<string, string> = {
  claude: "Claude Code",
  codex: "Codex",
  gemini: "Gemini CLI",
  copilot: "Copilot CLI",
  cursor: "Cursor",
  opencode: "OpenCode",
};

export const agentLabel = (a?: string) => (a ? (AGENT_LABELS[a] ?? a) : "Agent");

export const STATE_LABELS: Record<AgentState, string> = {
  working: "Working",
  waiting: "Needs approval",
  finished: "Finished",
  idle: "Idle",
};

/** The agent's state; a pane with only a recorded session (no hooks seen yet) counts as idle. */
export function stateOf(p: Pane): AgentState | null {
  if (p.status) return p.status.state;
  return p.agent ? "idle" : null;
}

export function fmtTokens(n: number): string {
  if (n < 1000) return String(n);
  if (n < 1e6) return `${(n / 1000).toFixed(n < 1e4 ? 1 : 0)}k`;
  if (n < 1e9) return `${(n / 1e6).toFixed(n < 1e7 ? 2 : 1)}M`;
  return `${(n / 1e9).toFixed(2)}B`;
}

export function fmtCost(c: number): string {
  if (c === 0) return "$0";
  if (c < 0.01) return "<$0.01";
  if (c < 100) return `$${c.toFixed(2)}`;
  return `$${Math.round(c).toLocaleString()}`;
}

export const totalTokens = (t: Tokens) => t.input + t.output + t.cache_write + t.cache_read;

export function addTokens(a: Tokens, b: Tokens): Tokens {
  return {
    input: a.input + b.input,
    output: a.output + b.output,
    cache_write: a.cache_write + b.cache_write,
    cache_read: a.cache_read + b.cache_read,
    cost: a.cost + b.cost,
    unpriced: a.unpriced || b.unpriced,
    messages: a.messages + b.messages,
  };
}

export const ZERO: Tokens = { input: 0, output: 0, cache_write: 0, cache_read: 0, cost: 0, unpriced: false, messages: 0 };

export function tokensTitle(t: Tokens, what: string): string {
  return [
    `${what}: ${fmtTokens(totalTokens(t))} tokens over ${t.messages} message${t.messages === 1 ? "" : "s"}`,
    `input ${fmtTokens(t.input)} · output ${fmtTokens(t.output)} · cache write ${fmtTokens(t.cache_write)} · cache read ${fmtTokens(t.cache_read)}`,
    t.cost > 0 || !t.unpriced ? `≈ ${fmtCost(t.cost)} at API list prices${t.unpriced ? " (some models unpriced)" : ""}` : "no price for this model (tokens only)",
  ].join("\n");
}

export function fmtElapsed(ms: number): string {
  const s = Math.max(0, Math.floor(ms / 1000));
  if (s < 60) return `${s}s`;
  const m = Math.floor(s / 60);
  if (m < 60) return `${m}m ${String(s % 60).padStart(2, "0")}s`;
  const h = Math.floor(m / 60);
  if (h < 24) return `${h}h ${String(m % 60).padStart(2, "0")}m`;
  return `${Math.floor(h / 24)}d ${h % 24}h`;
}

export function fmtUntil(ts: number): string {
  const ms = ts - Date.now();
  if (ms <= 0) return "now";
  const m = Math.round(ms / 60000);
  if (m < 60) return `${m}m`;
  const h = Math.floor(m / 60);
  return h < 48 ? `${h}h ${m % 60}m` : `${Math.round(h / 24)}d`;
}

export interface Located {
  pane: Pane;
  ws: Workspace;
  wsIndex: number;
  surface: Id;
  tab: string;
}

/** Every pane with where it lives, in sidebar order. */
export function locatePanes(m: Model): Located[] {
  const out: Located[] = [];
  m.workspaces.forEach((ws, wsIndex) => {
    for (const s of ws.surfaces) {
      for (const id of panesOf(s.root)) {
        const pane = m.panes[id];
        if (pane) out.push({ pane, ws, wsIndex, surface: s.id, tab: s.title ?? paneLabel(m.panes[s.focused]) ?? "Terminal" });
      }
    }
  });
  return out;
}

/** Panes running (or that ran) a coding agent. */
export const agentPanes = (m: Model) => locatePanes(m).filter((l) => stateOf(l.pane) !== null);

/** The terminal in `ws` an agent most likely runs in: one with agent state, else any terminal. */
export function agentTarget(m: Model, ws: Workspace | undefined): Pane | undefined {
  if (!ws) return undefined;
  const panes = ws.surfaces.flatMap((s) => panesOf(s.root)).map((p) => m.panes[p]).filter((p): p is Pane => !!p && p.kind.type === "terminal" && !p.exited);
  const rank = (p: Pane) => (p.status?.state === "finished" ? 4 : p.status?.state === "idle" ? 3 : p.status ? 2 : p.agent ? 1 : 0);
  return [...panes].sort((a, b) => rank(b) - rank(a) || (b.status?.since ?? 0) - (a.status?.since ?? 0))[0];
}

/** Folder to branch from for "New agent workspace": the focused pane's repository. */
export function newAgentDir(m: Model): string | null {
  const p = focusedPane(m);
  return p?.git?.root ?? p?.local_cwd ?? activeWorkspace(m)?.folder ?? null;
}

export function openNewAgent(dir?: string | null) {
  const s = useStore.getState();
  s.set({ overlay: "newAgent", newAgentDir: dir ?? newAgentDir(s.model) });
}

export function openRemoveWorktree(ws: Id) {
  useStore.getState().set({ overlay: "removeWorktree", removeWorktree: ws });
}

/** Open the broadcast bar on `panes` (default: every terminal in the current workspace). */
export function openBroadcast(panes?: Id[]) {
  const s = useStore.getState();
  const ws = activeWorkspace(s.model);
  const def = ws ? ws.surfaces.flatMap((x) => panesOf(x.root)).filter((p) => s.model.panes[p]?.kind.type === "terminal") : [];
  s.set({ broadcast: { open: true, panes: panes ?? (s.broadcast.panes.length ? s.broadcast.panes.filter((p) => s.model.panes[p]) : def) } });
}

export function openDiff(dir?: string, near?: Id) {
  return api.diffOpen(dir, near).catch((e) => window.alert(String(e)));
}
