import { useEffect, useLayoutEffect, useRef, useState, type PointerEvent as ReactPointerEvent, type ReactNode } from "react";
import { api } from "../lib/api";
import { paneLabel, panesOf, shortPath, useStore, workspaceUnread } from "../state/store";
import type { AccountTool, Config, Model, Workspace } from "../types";
import { openFolder } from "../lib/files";
import { FilesIcon, FolderIcon } from "./icons";
import { openPort, openUrl } from "../lib/open";
import { AttentionMenu } from "./AttentionMenu";
import { chordsFor, prettyChord } from "../lib/keymap";
import { useReorder } from "../lib/reorder";
import { addTokens, fmtCost, fmtTokens, openDiff, openNewAgent, openRemoveWorktree, STATE_LABELS, tokensTitle, totalTokens, ZERO } from "../lib/agents";
import type { AgentState, WorkspaceTemplate } from "../types";

const NO_TEMPLATES: WorkspaceTemplate[] = [];
const applyTemplate = (t: WorkspaceTemplate) => import("./Templates").then((m) => m.applyTemplate(t));

const COLORS = ["", "#f5b53d", "#5fa8ff", "#8fd18b", "#ef6b73", "#c98bf5", "#5fd1d1"];

export function Sidebar() {
  const model = useStore((s) => s.model);
  const info = useStore((s) => s.info);
  const reorder = useReorder("y", (from, to) => {
    const w = useStore.getState().model.workspaces[from];
    if (w) api.moveWorkspace(w.id, to);
  });
  const [menu, setMenu] = useState(false);
  const templates = useStore((s) => s.config?.config.templates) ?? NO_TEMPLATES;

  return (
    <aside className="sidebar" aria-label="Workspaces">
      <div className="sidebar-header">
        <span className="brand">Hivetty</span>
        <BoardButton />
        <button className="icon-btn" title="Open folder… (Ctrl+Shift+O)" aria-label="Open folder" onClick={() => openFolder()}>
          <FolderIcon />
        </button>
        <div className="new-ws">
          <button title="New workspace (Ctrl+Shift+N)" aria-label="New workspace" onClick={() => api.newWorkspace()}>
            +
          </button>
          <button title="New workspace with profile" aria-label="New workspace with profile" aria-haspopup="menu" aria-expanded={menu} className="caret" onClick={() => setMenu((m) => !m)}>
            ▾
          </button>
          {menu && (
            <div className="menu" onMouseLeave={() => setMenu(false)}>
              {info?.profiles.map((p) => (
                <div
                  key={p.id}
                  className="menu-item"
                  onClick={() => {
                    setMenu(false);
                    api.newWorkspace({ profile: p.id });
                  }}
                >
                  {p.name}
                </div>
              ))}
              <div className="menu-sep" />
              <div className="menu-label">From template</div>
              {templates.map((t) => (
                <div
                  key={t.name}
                  className="menu-item"
                  title={`Lay out “${t.name}” on a folder you pick`}
                  onClick={() => {
                    setMenu(false);
                    void applyTemplate(t);
                  }}
                >
                  {t.name}…
                </div>
              ))}
              {model.workspaces.length > 0 && (
                <div
                  className="menu-item dim-item"
                  onClick={() => {
                    setMenu(false);
                    useStore.getState().set({ overlay: "saveTemplate" });
                  }}
                >
                  Save current workspace as template…
                </div>
              )}
            </div>
          )}
        </div>
      </div>
      <div className="ws-list" ref={reorder.container}>
        {model.workspaces.map((w, i) => (
          <WorkspaceItem
            key={w.id}
            ws={w}
            index={i}
            model={model}
            reorderClass={reorder.itemClass(i, model.workspaces.length)}
            onReorderStart={reorder.onPointerDown}
          />
        ))}
      </div>
      <div className="sidebar-footer">
        <AttentionMenu />
        <div className="footer-right">
          <FilesButton />
          <SettingsButton />
        </div>
      </div>
    </aside>
  );
}

function BoardButton() {
  const open = useStore((s) => s.overlay === "board");
  const waiting = useStore((s) => Object.values(s.model.panes).filter((p) => p.status?.state === "waiting").length);
  const working = useStore((s) => Object.values(s.model.panes).filter((p) => p.status?.state === "working").length);
  const chord = chordsFor("agents.board")[0];
  return (
    <button
      className={`icon-btn board-btn ${open ? "open" : ""} ${waiting ? "waiting" : ""}`}
      title={`Agent board${working ? ` · ${working} working` : ""}${waiting ? ` · ${waiting} need approval` : ""}${chord ? ` (${prettyChord(chord)})` : ""}`}
      aria-label="Agent status board"
      aria-haspopup="dialog"
      aria-expanded={open}
      onClick={() => useStore.getState().set({ overlay: open ? null : "board" })}
    >
      <svg width="15" height="15" viewBox="0 0 16 16" aria-hidden="true">
        <rect x="1.5" y="1.5" width="5.5" height="5.5" rx="1.2" fill="none" stroke="currentColor" strokeWidth="1.3" />
        <rect x="9" y="1.5" width="5.5" height="5.5" rx="1.2" fill="none" stroke="currentColor" strokeWidth="1.3" />
        <rect x="1.5" y="9" width="5.5" height="5.5" rx="1.2" fill="none" stroke="currentColor" strokeWidth="1.3" />
        <rect x="9" y="9" width="5.5" height="5.5" rx="1.2" fill="none" stroke="currentColor" strokeWidth="1.3" />
      </svg>
      {working + waiting > 0 && <span className={`board-count ${waiting ? "waiting" : ""}`}>{working + waiting}</span>}
    </button>
  );
}

function FilesButton() {
  const open = useStore((s) => s.filesOpen);
  const chord = chordsFor("files.toggle")[0];
  return (
    <button
      className={`side-btn ${open ? "open" : ""}`}
      title={`File explorer${chord ? ` (${prettyChord(chord)})` : ""}`}
      aria-label="File explorer"
      aria-pressed={open}
      onClick={() => useStore.getState().set({ filesOpen: !open })}
    >
      <FilesIcon size={15} />
      <span>Files</span>
    </button>
  );
}

const TOOLS: [AccountTool, string][] = [
  ["claude", "Claude Code"],
  ["codex", "Codex"],
];

/** Display name of the account `ws` uses for `tool`, or null when it's the tool's own login. */
function effectiveAccount(cfg: Config | undefined, ws: Workspace, tool: AccountTool): string | null {
  if (!cfg) return null;
  const a = cfg.accounts;
  const id = ws.accounts?.[tool] ?? (tool === "claude" ? a.default_claude : a.default_codex);
  if (!id || id === "default") return null;
  return a[tool].find((x) => x.id === id)?.name ?? null;
}

function AccountMenu({ ws, cfg, onDone }: { ws: Workspace; cfg: Config | undefined; onDone: () => void }) {
  if (!cfg) return null;
  const any = cfg.accounts.claude.length + cfg.accounts.codex.length > 0;
  if (!any) {
    return (
      <div
        className="menu-item"
        onClick={() => {
          onDone();
          useStore.getState().set({ overlay: "settings", settingsSection: "accounts" });
        }}
      >
        Add Claude / Codex accounts…
      </div>
    );
  }
  return (
    <>
      {TOOLS.filter(([t]) => cfg.accounts[t].length > 0).map(([tool, label]) => {
        const pick = ws.accounts?.[tool] ?? null;
        const defId = (tool === "claude" ? cfg.accounts.default_claude : cfg.accounts.default_codex) ?? "default";
        const defName = defId === "default" ? `${label} login` : cfg.accounts[tool].find((a) => a.id === defId)?.name ?? `${label} login`;
        const opt = (id: string | null, name: string) => (
          <div
            key={id ?? "inherit"}
            className={`menu-item check ${pick === id ? "on" : ""}`}
            role="menuitemradio"
            aria-checked={pick === id}
            onClick={() => {
              onDone();
              api.workspaceSetAccount(ws.id, tool, id);
            }}
          >
            {name}
          </div>
        );
        return (
          <div key={tool} className="menu-group">
            <div className="menu-label">{label} account</div>
            {opt(null, `Settings default (${defName})`)}
            {opt("default", `${label} login`)}
            {cfg.accounts[tool].map((a) => opt(a.id, a.name))}
          </div>
        );
      })}
      <div className="menu-hint">Applies to the next command in this workspace's terminals (running sessions keep their account).</div>
    </>
  );
}

function SettingsButton() {
  const open = useStore((s) => s.overlay === "settings");
  const chord = chordsFor("settings.open")[0];
  return (
    <button
      className={`side-btn settings-btn ${open ? "open" : ""}`}
      title={`Settings and themes${chord ? ` (${prettyChord(chord)})` : ""}`}
      aria-label="Settings"
      aria-haspopup="dialog"
      aria-expanded={open}
      onClick={() => useStore.getState().set({ overlay: open ? null : "settings" })}
    >
      <svg width="15" height="15" viewBox="0 0 16 16" aria-hidden="true">
        <path
          fill="currentColor"
          fillRule="evenodd"
          d="M6.7 1h2.6l.4 2 .9.4 1.7-1.1 1.8 1.8-1.1 1.7.4.9 2 .4v2.6l-2 .4-.4.9 1.1 1.7-1.8 1.8-1.7-1.1-.9.4-.4 2H6.7l-.4-2-.9-.4-1.7 1.1-1.8-1.8 1.1-1.7-.4-.9-2-.4V6.7l2-.4.4-.9-1.1-1.7 1.8-1.8 1.7 1.1.9-.4.4-2ZM8 10.4a2.4 2.4 0 1 0 0-4.8 2.4 2.4 0 0 0 0 4.8Z"
        />
      </svg>
      <span>Settings</span>
    </button>
  );
}

function WorkspaceItem({
  ws,
  index,
  model,
  reorderClass,
  onReorderStart,
}: {
  ws: Workspace;
  index: number;
  model: Model;
  reorderClass: string;
  onReorderStart: (index: number, e: ReactPointerEvent<HTMLElement>) => void;
}) {
  const [editing, setEditing] = useState(false);
  const [ctx, setCtx] = useState<{ x: number; y: number } | null>(null);
  const active = model.active_workspace === ws.id;
  const unread = workspaceUnread(model, ws.id);
  const surface = ws.surfaces.find((s) => s.id === ws.active_surface);
  const focused = surface ? model.panes[surface.focused] : undefined;
  const latest = [...model.notifications].reverse().find((n) => n.workspace === ws.id);
  const anyUnreadPane = ws.surfaces.some((s) => panesOf(s.root).some((p) => model.panes[p]?.unread));
  const running = ws.surfaces.some((s) => panesOf(s.root).some((p) => model.panes[p]?.running));
  const allPanes = ws.surfaces.flatMap((s) => panesOf(s.root)).map((p) => model.panes[p]).filter(Boolean);
  const git = focused?.git ?? allPanes.find((p) => p.git)?.git;
  const ports = [...new Set(allPanes.flatMap((p) => p.ports ?? []))].sort((a, b) => a - b);
  const cfg = useStore((s) => s.config?.config);
  const accountChips = TOOLS.map(([tool, label]) => [tool, label, effectiveAccount(cfg, ws, tool)] as const).filter(([, , name]) => name);
  const usage = useStore((s) => s.usage);
  const tokens = allPanes.reduce((t, p) => (usage?.panes[p.id] ? addTokens(t, usage.panes[p.id]) : t), ZERO);
  const states: Partial<Record<AgentState, number>> = {};
  for (const p of allPanes) if (p.status && p.status.state !== "idle") states[p.status.state] = (states[p.status.state] ?? 0) + 1;
  const stateChips = (["waiting", "working", "finished"] as AgentState[]).filter((s) => states[s]);

  return (
    <div
      className={`ws-item ${active ? "active" : ""} ${reorderClass} ${anyUnreadPane ? "attention" : ""}`}
      style={{ borderLeftColor: ws.color ?? "transparent" }}
      role="button"
      tabIndex={0}
      aria-current={active ? "true" : undefined}
      aria-label={`Workspace ${index + 1}: ${ws.name}${unread ? `, ${unread} unread` : ""}${running ? ", running" : ""}`}
      onKeyDown={(e) => {
        if (!editing && (e.key === "Enter" || e.key === " ") && e.target === e.currentTarget) {
          e.preventDefault();
          api.activateWorkspace(ws.id);
        }
      }}
      data-reorder-index={index}
      onPointerDown={(e) => {
        if (!editing) onReorderStart(index, e);
      }}
      onClick={() => api.activateWorkspace(ws.id)}
      onDoubleClick={() => setEditing(true)}
      onContextMenu={(e) => {
        e.preventDefault();
        setCtx({ x: e.clientX, y: e.clientY });
      }}
      onMouseLeave={() => setCtx(null)}
    >
      <div className="ws-row">
        <span className="ws-index">{index < 8 ? index + 1 : ""}</span>
        {editing ? (
          <input
            autoFocus
            className="ws-rename"
            defaultValue={ws.name}
            onClick={(e) => e.stopPropagation()}
            onBlur={(e) => {
              api.updateWorkspace(ws.id, { name: e.currentTarget.value });
              setEditing(false);
            }}
            onKeyDown={(e) => {
              if (e.key === "Enter") e.currentTarget.blur();
              if (e.key === "Escape") setEditing(false);
            }}
          />
        ) : (
          <span className="ws-name">{ws.name}</span>
        )}
        {ws.muted && <MutedIcon />}
        {running && <span className="ws-running" title="Command running" />}
        {unread > 0 && <span className="badge">{unread}</span>}
      </div>
      {ws.description && <div className="ws-desc">{ws.description}</div>}
      <div className="ws-meta">
        {focused?.cwd ? shortPath(focused.cwd) : paneLabel(focused)}
        {ws.surfaces.length > 1 && <span className="ws-tabs"> · {ws.surfaces.length} tabs</span>}
      </div>
      {(git || ports.length > 0 || ws.remote || accountChips.length > 0 || stateChips.length > 0 || tokens.messages > 0 || ws.worktree) && (
        <div className="ws-chips">
          {ws.remote && (
            <span className="chip remote" title={`SSH: ${ws.remote.host}${ws.remote.port ? `:${ws.remote.port}` : ""}\nBrowser panes here go through an ssh tunnel`}>
              ⇄ {ws.remote.host.split("@").pop()}
            </span>
          )}
          {stateChips.map((s) => (
            <span key={s} className={`chip agent-state ${s}`} title={`${states[s]} agent${states[s] === 1 ? "" : "s"}: ${STATE_LABELS[s].toLowerCase()}`}>
              <span className={`dot ${s}`} />
              {states[s]! > 1 ? `${states[s]} ` : ""}
              {s === "waiting" ? "approve" : s}
            </span>
          ))}
          {ws.worktree && (
            <span className="chip worktree" title={`Agent worktree\n${ws.worktree.path}\nRight-click the workspace to remove it`}>
              worktree
            </span>
          )}
          {git && (
            <span
              className="chip branch clickable"
              title={`${git.root}\nClick to review the changes`}
              onClick={(e) => {
                e.stopPropagation();
                void openDiff(git.root, focused?.id);
              }}
            >
              <BranchIcon />
              {git.branch}
              {git.dirty && <span className="dirty" title="Uncommitted changes">●</span>}
            </span>
          )}
          {git?.pr && (
            <span
              className={`chip pr ${git.pr.state.toLowerCase()} ${git.pr.draft ? "draft" : ""}`}
              title={`${git.pr.title}\nChecks: ${git.pr.checks}`}
              onClick={(e) => {
                e.stopPropagation();
                openUrl(git.pr!.url);
              }}
            >
              <span className={`checks ${git.pr.checks}`} />#{git.pr.number}
            </span>
          )}
          {accountChips.map(([tool, label, name]) => (
            <span key={tool} className={`chip account ${tool}`} title={`New terminals here use the ${label} account "${name}"
Right-click the workspace to change it`}>
              {tool === "claude" ? "✳" : "◎"} {name}
            </span>
          ))}
          {tokens.messages > 0 && (
            <span className="chip usage" title={tokensTitle(tokens, "Agents in this workspace")}>
              {fmtTokens(totalTokens(tokens))}
              {tokens.cost > 0 && ` · ${fmtCost(tokens.cost)}`}
            </span>
          )}
          {ports.map((port) => (
            <span
              key={port}
              className="chip port"
              title={`Open http://localhost:${port}`}
              onClick={(e) => {
                e.stopPropagation();
                openPort(port);
              }}
            >
              :{port}
            </span>
          ))}
        </div>
      )}
      {latest && <div className={`ws-notif ${latest.read ? "" : "unread"}`}>{latest.title ? `${latest.title}: ` : ""}{latest.body}</div>}
      {ctx && (
        <FloatingMenu at={ctx} onClose={() => setCtx(null)}>
          <div className="menu-item" onClick={() => { setCtx(null); setEditing(true); }}>Rename</div>
          <div
            className="menu-item"
            onClick={() => {
              setCtx(null);
              const d = window.prompt("Workspace description", ws.description ?? "");
              if (d !== null) api.updateWorkspace(ws.id, { description: d });
            }}
          >
            Edit description
          </div>
          <div
            className="menu-item"
            onClick={async () => {
              setCtx(null);
              const dir = await api.pickFolder(`Folder for ${ws.name}`, ws.folder ?? undefined);
              if (dir) {
                await api.workspaceSetFolder(ws.id, dir);
                useStore.getState().set({ filesOpen: true });
              }
            }}
          >
            {ws.folder ? "Change folder…" : "Set folder…"}
          </div>
          <div className="menu-sep" />
          {git && (
            <div className="menu-item" onClick={() => { setCtx(null); void openDiff(git.root, focused?.id); }}>
              Review changes
            </div>
          )}
          <div className="menu-item" onClick={() => { setCtx(null); openNewAgent(git?.root ?? ws.folder ?? focused?.local_cwd); }}>
            New agent workspace from here…
          </div>
          {ws.worktree && (
            <div className="menu-item danger" onClick={() => { setCtx(null); openRemoveWorktree(ws.id); }}>
              Remove worktree…
            </div>
          )}
          <div className="menu-item" onClick={() => { setCtx(null); void api.updateWorkspace(ws.id, { muted: !ws.muted }); }}>
            {ws.muted ? "Unmute notifications" : "Mute notifications"}
          </div>
          <div className="menu-item" onClick={() => { setCtx(null); api.activateWorkspace(ws.id); useStore.getState().set({ overlay: "saveTemplate" }); }}>
            Save as template…
          </div>
          <div className="menu-sep" />
          <AccountMenu ws={ws} cfg={cfg} onDone={() => setCtx(null)} />
          <div className="menu-sep" />
          <div className="menu-colors">
            {COLORS.map((c) => (
              <span key={c || "none"} className="swatch" style={{ background: c || "transparent" }} onClick={() => api.updateWorkspace(ws.id, { color: c })} />
            ))}
          </div>
          <div className="menu-item danger" onClick={() => api.closeWorkspace(ws.id)}>Close workspace</div>
        </FloatingMenu>
      )}
    </div>
  );
}

/** A right-click menu at the pointer, kept fully inside the window (the sidebar is narrow, and a
 * menu anchored to it got cut off at the window's left edge). */
function FloatingMenu({ at, onClose, children }: { at: { x: number; y: number }; onClose: () => void; children: ReactNode }) {
  const ref = useRef<HTMLDivElement>(null);
  const [pos, setPos] = useState({ left: at.x - 4, top: at.y - 4 });
  useLayoutEffect(() => {
    const el = ref.current;
    if (!el) return;
    const pad = 8;
    const { width, height } = el.getBoundingClientRect();
    setPos({
      left: Math.max(pad, Math.min(at.x - 4, window.innerWidth - width - pad)),
      top: Math.max(pad, Math.min(at.y - 4, window.innerHeight - height - pad)),
    });
  }, [at.x, at.y]);
  useEffect(() => {
    const key = (e: KeyboardEvent) => e.key === "Escape" && onClose();
    window.addEventListener("keydown", key);
    window.addEventListener("blur", onClose);
    return () => {
      window.removeEventListener("keydown", key);
      window.removeEventListener("blur", onClose);
    };
  }, [onClose]);
  // events inside still bubble to the workspace row: don't let them select, drag or rename it
  const stop = (e: React.SyntheticEvent) => e.stopPropagation();
  return (
    <div ref={ref} className="menu ctx" role="menu" style={pos} onClick={stop} onPointerDown={stop} onDoubleClick={stop} onContextMenu={(e) => { e.preventDefault(); e.stopPropagation(); }}>
      {children}
    </div>
  );
}

function MutedIcon() {
  return (
    <svg className="ws-muted" width="12" height="12" viewBox="0 0 16 16" role="img" aria-label="Muted">
      <title>Notifications muted</title>
      <path d="M2 6h3l4-3v10l-4-3H2z" fill="currentColor" />
      <path d="M11 6l4 4M15 6l-4 4" stroke="currentColor" strokeWidth="1.4" strokeLinecap="round" />
    </svg>
  );
}

function BranchIcon() {
  return (
    <svg width="10" height="10" viewBox="0 0 16 16" aria-hidden="true">
      <path
        fill="currentColor"
        d="M5 3.25a.75.75 0 1 1-1.5 0 .75.75 0 0 1 1.5 0Zm0 2.122a2.25 2.25 0 1 0-1.5 0v5.256a2.25 2.25 0 1 0 1.5 0V9.5h3.25A2.75 2.75 0 0 0 11 6.75v-.378a2.25 2.25 0 1 0-1.5 0v.378c0 .69-.56 1.25-1.25 1.25H5V5.372ZM4.25 12a.75.75 0 1 0 0 1.5.75.75 0 0 0 0-1.5Zm6-8.75a.75.75 0 1 0 0 1.5.75.75 0 0 0 0-1.5Z"
      />
    </svg>
  );
}
