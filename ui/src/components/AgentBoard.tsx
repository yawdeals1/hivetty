import { useEffect, useMemo, useState } from "react";
import { listen } from "@tauri-apps/api/event";
import { api } from "../lib/api";
import { paneLabel, useStore } from "../state/store";
import { closeOverlay } from "./Overlays";
import type { AccountUsage, AgentState, Id, RoutingStatus } from "../types";
import { UsageHistory } from "./UsageHistory";
import {
  agentLabel,
  agentPanes,
  fmtCost,
  fmtElapsed,
  fmtTokens,
  fmtUntil,
  openBroadcast,
  openDiff,
  openNewAgent,
  openRemoveWorktree,
  STATE_LABELS,
  stateOf,
  tokensTitle,
  totalTokens,
  type Located,
} from "../lib/agents";
import { chordsFor, prettyChord } from "../lib/keymap";

const ORDER: AgentState[] = ["waiting", "working", "finished", "idle"];

/** Every coding agent in one grid: what it's doing, for how long, on which branch, what it
 * last said and what it has used; approve, open, review or broadcast from here. */
export function AgentBoard() {
  const model = useStore((s) => s.model);
  const usage = useStore((s) => s.usage);
  const [now, setNow] = useState(Date.now());
  const [selected, setSelected] = useState<Set<Id>>(new Set());
  const [filter, setFilter] = useState<AgentState | "all">("all");
  const [view, setView] = useState<"sessions" | "history">("sessions");
  const [routing, setRouting] = useState<RoutingStatus | null>(null);

  useEffect(() => {
    const t = setInterval(() => setNow(Date.now()), 1000);
    return () => clearInterval(t);
  }, []);
  useEffect(() => {
    const load = () => {
      void api.usageSummary().then((u) => useStore.getState().set({ usage: u }));
      void api.routingStatus().then(setRouting).catch(() => {});
    };
    load();
    const t = setInterval(load, 15_000);
    const un = listen("routing-changed", load);
    return () => {
      clearInterval(t);
      void un.then((f) => f());
    };
  }, []);
  useEffect(() => {
    const k = (e: KeyboardEvent) => {
      if (e.key === "Escape") {
        e.stopPropagation();
        closeOverlay();
      }
    };
    window.addEventListener("keydown", k, true);
    return () => window.removeEventListener("keydown", k, true);
  }, []);

  const all = useMemo(() => {
    const list = agentPanes(model);
    return list.sort((a, b) => ORDER.indexOf(stateOf(a.pane)!) - ORDER.indexOf(stateOf(b.pane)!) || (b.pane.status?.since ?? 0) - (a.pane.status?.since ?? 0));
  }, [model]);
  const counts = useMemo(() => {
    const c: Record<AgentState, number> = { working: 0, waiting: 0, finished: 0, idle: 0 };
    for (const l of all) c[stateOf(l.pane)!]++;
    return c;
  }, [all]);
  const shown = filter === "all" ? all : all.filter((l) => stateOf(l.pane) === filter);
  const live = [...selected].filter((id) => model.panes[id]);

  const toggle = (id: Id) =>
    setSelected((s) => {
      const n = new Set(s);
      if (n.has(id)) n.delete(id);
      else n.add(id);
      return n;
    });
  const go = (id: Id) => {
    closeOverlay();
    void api.focusPane(id);
  };
  const broadcastChord = chordsFor("broadcast.toggle")[0];

  return (
    <div className="overlay-backdrop board-backdrop" onMouseDown={closeOverlay}>
      <div className="board" role="dialog" aria-label="Agent status board" onMouseDown={(e) => e.stopPropagation()}>
        <div className="board-head">
          <h2>Agents</h2>
          <div className="board-filters board-views" role="tablist" aria-label="View">
            <button role="tab" aria-selected={view === "sessions"} className={view === "sessions" ? "on" : ""} onClick={() => setView("sessions")}>Sessions</button>
            <button role="tab" aria-selected={view === "history"} className={view === "history" ? "on" : ""} onClick={() => setView("history")}>Usage history</button>
          </div>
          {view === "sessions" && <div className="board-filters" role="tablist">
            <button role="tab" aria-selected={filter === "all"} className={filter === "all" ? "on" : ""} onClick={() => setFilter("all")}>
              All <span className="num">{all.length}</span>
            </button>
            {ORDER.map((s) => (
              <button key={s} role="tab" aria-selected={filter === s} className={`st-${s} ${filter === s ? "on" : ""}`} onClick={() => setFilter(s)} disabled={!counts[s] && filter !== s}>
                <span className={`dot ${s}`} /> {STATE_LABELS[s]} <span className="num">{counts[s]}</span>
              </button>
            ))}
          </div>}
          <span className="spacer" />
          <button
            disabled={live.length === 0}
            title={`Type the same text into the selected agents${broadcastChord ? ` (${prettyChord(broadcastChord)})` : ""}`}
            onClick={() => {
              closeOverlay();
              openBroadcast(live);
            }}
          >
            Broadcast to {live.length || "selected"}
          </button>
          <button
            className="primary"
            onClick={() => {
              closeOverlay();
              openNewAgent();
            }}
          >
            New agent workspace…
          </button>
          <button className="board-close" aria-label="Close" onClick={closeOverlay}>×</button>
        </div>
        {routing && routing.enabled && routing.limits.length > 0 && (
          <div className="routing-banner" role="status">
            {routing.limits.map((l) => (
              <div key={`${l.tool}:${l.id}`} className="routing-row">
                <span className="routing-icon" aria-hidden>⇄</span>
                <span>
                  <b>{l.name}</b> hit its {limitLabel(l.kind)} limit.{" "}
                  {l.routed_to ? (
                    <>New sessions use <b>{l.routed_to}</b> until {fmtClock(l.until)}{routing.moved > 0 ? `; ${routing.moved} session${routing.moved === 1 ? "" : "s"} moved over and will move back once idle` : ""}.</>
                  ) : (
                    <>No other signed-in account is free; it resets at {fmtClock(l.until)}.</>
                  )}
                </span>
                <span className="spacer" />
                <button title="Treat this account as available again now" onClick={() => void api.routingClear(l.tool, l.id).then(() => api.routingStatus().then(setRouting))}>
                  Use it again
                </button>
              </div>
            ))}
          </div>
        )}
        {view === "history" ? (
          <UsageHistory />
        ) : (
        <>
        {usage && usage.accounts.some((a) => a.week.messages > 0) && <UsageStrip accounts={usage.accounts} />}
        {shown.length === 0 ? (
          <div className="board-empty">
            {all.length === 0 ? (
              <>
                <p>No coding agents running yet.</p>
                <p className="dim">Start claude or codex in any terminal, or make a new agent workspace on its own git worktree.</p>
              </>
            ) : (
              <p className="dim">None {STATE_LABELS[filter as AgentState].toLowerCase()}.</p>
            )}
          </div>
        ) : (
          <div className="board-grid">
            {shown.map((l) => (
              <Card key={l.pane.id} l={l} now={now} selected={selected.has(l.pane.id)} onToggle={() => toggle(l.pane.id)} onGo={() => go(l.pane.id)} tokens={usage?.panes[l.pane.id]} />
            ))}
          </div>
        )}
        </>
        )}
        <div className="board-foot dim">Cost is an estimate at API list prices; on a Claude or ChatGPT plan you aren't billed per token.</div>
      </div>
    </div>
  );
}

function limitLabel(kind: string): string {
  if (kind === "five_hour" || kind === "5h") return "5-hour";
  if (kind === "seven_day" || kind === "weekly") return "weekly";
  if (kind.startsWith("seven_day_")) return `weekly ${kind.slice(10)}`;
  return "usage";
}

function fmtClock(ts: number): string {
  const d = new Date(ts);
  const sameDay = d.toDateString() === new Date().toDateString();
  return d.toLocaleString(undefined, sameDay ? { hour: "numeric", minute: "2-digit" } : { weekday: "short", hour: "numeric", minute: "2-digit" });
}

function UsageStrip({ accounts }: { accounts: AccountUsage[] }) {
  return (
    <div className="usage-strip">
      {accounts
        .filter((a) => a.week.messages > 0)
        .map((a) => (
          <div key={`${a.tool}:${a.id}`} className="usage-card">
            <div className="usage-name">
              <span className={`tool ${a.tool}`}>{a.tool === "claude" ? "✳" : "◎"}</span> {a.name}
              {a.limited_until && (
                <span className="limited-badge" title={`Out of its plan limit until ${fmtClock(a.limited_until)}${a.routed_to ? `; new sessions use ${a.routed_to}` : ""}`}>
                  Limited · {fmtUntil(a.limited_until)}
                </span>
              )}
            </div>
            {a.limits.length > 0 ? (
              a.limits.map((r) => (
                <div key={r.label} className="usage-limit" title={`${r.used_percent.toFixed(0)}% of the ${r.label} limit used${r.resets_at ? `, resets in ${fmtUntil(r.resets_at)}` : ""}`}>
                  <span className="lbl">{r.label}</span>
                  <span className={`meter ${r.used_percent >= 90 ? "hot" : r.used_percent >= 70 ? "warm" : ""}`}><span style={{ width: `${Math.min(100, r.used_percent)}%` }} /></span>
                  <span className="num">{r.used_percent.toFixed(0)}%</span>
                  {r.resets_at && <span className="dim num">{fmtUntil(r.resets_at)}</span>}
                </div>
              ))
            ) : (
              <div className="usage-limit" title={tokensTitle(a.block, "This 5-hour block")}>
                <span className="lbl">5h</span>
                <span className="num">{fmtTokens(totalTokens(a.block))}</span>
                {a.block.cost > 0 && <span className="num">{fmtCost(a.block.cost)}</span>}
                <span className="dim">{a.block_resets ? `resets in ${fmtUntil(a.block_resets)}` : "no active block"}</span>
              </div>
            )}
            <div className="usage-row">
              <span title={tokensTitle(a.today, "Today")}>Today {fmtTokens(totalTokens(a.today))}{a.today.cost > 0 && ` · ${fmtCost(a.today.cost)}`}</span>
              <span title={tokensTitle(a.week, "Last 7 days")}>7 days {fmtTokens(totalTokens(a.week))}{a.week.cost > 0 && ` · ${fmtCost(a.week.cost)}`}</span>
            </div>
          </div>
        ))}
    </div>
  );
}

function Card({ l, now, selected, onToggle, onGo, tokens }: { l: Located; now: number; selected: boolean; onToggle: () => void; onGo: () => void; tokens?: import("../types").Tokens }) {
  const { pane, ws } = l;
  const state = stateOf(pane)!;
  const agent = pane.status?.agent ?? pane.agent?.agent;
  const since = pane.status?.since;
  const git = pane.git;
  const answer = (c: "allow" | "always" | "deny") => api.agentAnswer(pane.id, c).catch((e) => window.alert(String(e)));
  return (
    <div className={`board-card ${state} ${selected ? "selected" : ""}`}>
      <div className="card-top">
        <input type="checkbox" checked={selected} onChange={onToggle} aria-label={`Select ${l.tab} for broadcast`} disabled={pane.kind.type !== "terminal"} />
        <span className={`state-badge ${state}`}>
          <span className={`dot ${state}`} />
          {STATE_LABELS[state]}
        </span>
        {since && <span className="elapsed num" title={new Date(since).toLocaleString()}>{fmtElapsed(now - since)}</span>}
        <span className="spacer" />
        <span className="agent-name">{agentLabel(agent)}</span>
      </div>
      <button className="card-where" onClick={onGo} title="Go to this session">
        <span className="ws-dot" style={{ background: ws.color ?? "var(--text-faint)" }} />
        {ws.name} <span className="sep">›</span> {paneLabel(pane) ?? l.tab}
      </button>
      <div className="card-chips">
        {git && (
          <span className="chip branch" title={git.root}>
            ⑂ {git.branch}
            {git.dirty && <span className="dirty">●</span>}
          </span>
        )}
        {ws.worktree && <span className="chip worktree" title={ws.worktree.path}>worktree</span>}
        {tokens && (
          <span className="chip usage" title={tokensTitle(tokens, "This session")}>
            {fmtTokens(totalTokens(tokens))}
            {tokens.cost > 0 && ` · ${fmtCost(tokens.cost)}`}
          </span>
        )}
      </div>
      <div className={`card-msg ${pane.status?.message ? "" : "dim"}`}>{pane.status?.message ?? (state === "idle" ? "No turn yet." : "")}</div>
      <div className="card-actions">
        {state === "waiting" && (
          <>
            <button className="primary" onClick={() => answer("allow")} title="Approve once (sends 1)">Allow</button>
            <button onClick={() => answer("always")} title="Approve and don't ask again (sends 2)">Always</button>
            <button className="danger" onClick={() => answer("deny")} title="Decline (sends Esc)">Deny</button>
          </>
        )}
        <span className="spacer" />
        {git && (
          <button
            onClick={() => {
              closeOverlay();
              void openDiff(git.root, pane.id);
            }}
          >
            Changes
          </button>
        )}
        {ws.worktree && (
          <button
            className="danger-quiet"
            onClick={() => {
              closeOverlay();
              openRemoveWorktree(ws.id);
            }}
          >
            Remove…
          </button>
        )}
        <button onClick={onGo}>Open</button>
      </div>
    </div>
  );
}
