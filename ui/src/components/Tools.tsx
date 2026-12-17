// Prompt picker and dialogs, search across panes, command history and the recording replayer.
import { useEffect, useMemo, useRef, useState } from "react";
import { Terminal } from "@xterm/xterm";
import { WebglAddon } from "@xterm/addon-webgl";
import { api } from "../lib/api";
import { fuzzyScore } from "../lib/actions";
import { insertPrompt, promptActionId, savePrompt } from "../lib/prompts";
import { allTerminals, focusTerminal, loadImageSupport, termSettings, terminalEntry } from "../lib/terminals";
import { commandsOf, onMarksChanged, outputText, revealCommand, type CommandMark } from "../lib/marks";
import { chordsFor, prettyChord } from "../lib/keymap";
import { compressTimes, IDLE_CAP, parseCast, type Cast } from "../lib/cast";
import { focusedPane, paneLabel, panesOf, useStore } from "../state/store";
import { closeOverlay } from "./Overlays";
import type { Id, Model } from "../types";

const st = () => useStore.getState();
const NO_PROMPTS: never[] = [];

// ---------------------------------------------------------------- prompts

export function PromptPicker() {
  const prompts = useStore((s) => s.prompts);
  const [q, setQ] = useState("");
  const [sel, setSel] = useState(0);
  const results = useMemo(
    () =>
      prompts
        .map((p) => ({ p, s: q ? Math.max(fuzzyScore(q, p.name), fuzzyScore(q, p.text) - 8) : 0 }))
        .filter((r) => r.s >= 0)
        .sort((a, b) => b.s - a.s)
        .map((r) => r.p),
    [prompts, q],
  );
  const choose = (i: number) => {
    const p = results[i];
    closeOverlay();
    if (p) setTimeout(() => void insertPrompt(p), 0);
  };
  return (
    <div className="overlay-backdrop" onMouseDown={closeOverlay}>
      <div className="palette" onMouseDown={(e) => e.stopPropagation()} role="dialog" aria-label="Insert prompt">
        <input
          autoFocus
          placeholder="Insert a prompt…"
          value={q}
          onChange={(e) => {
            setQ(e.target.value);
            setSel(0);
          }}
          onKeyDown={(e) => {
            if (e.key === "Escape") closeOverlay();
            else if (e.key === "ArrowDown") { e.preventDefault(); setSel((s) => Math.min(results.length - 1, s + 1)); }
            else if (e.key === "ArrowUp") { e.preventDefault(); setSel((s) => Math.max(0, s - 1)); }
            else if (e.key === "Enter") choose(sel);
          }}
        />
        <div className="palette-list">
          {results.map((p, i) => (
            <div key={promptActionId(p)} className={`palette-item ${i === sel ? "sel" : ""}`} onMouseEnter={() => setSel(i)} onClick={() => choose(i)}>
              <span className="palette-title">
                <span>
                  {p.name}
                  {p.submit && <span className="prompt-tag">sends</span>}
                  {p.source && <span className="prompt-tag">project</span>}
                </span>
                <span className="palette-detail">{p.description || p.text.split("\n")[0].slice(0, 90)}</span>
              </span>
              <span className="chords">{chordsFor(promptActionId(p)).slice(0, 1).map(prettyChord).join(" ")}</span>
            </div>
          ))}
          {results.length === 0 && (
            <div className="palette-empty">
              {prompts.length === 0 ? "No prompts yet. Select text in a terminal and run “Save Selection as Prompt”, or add some in Settings → Prompts." : "No matching prompts"}
            </div>
          )}
        </div>
        <div className="palette-hint">
          Placeholders: {"{selection} {clipboard} {cwd} {branch} {date} {input:Question}"} ·{" "}
          <button className="link" onClick={() => st().set({ overlay: "settings", settingsSection: "prompts" })}>
            Manage prompts
          </button>
        </div>
      </div>
    </div>
  );
}

export function PromptInputDialog() {
  const pending = useStore((s) => s.promptInput);
  const [values, setValues] = useState<string[]>(() => pending?.questions.map(() => "") ?? []);
  if (!pending) return null;
  const finish = (answers: string[] | null) => {
    st().set({ overlay: null, promptInput: null });
    pending.resolve(answers);
  };
  return (
    <div className="overlay-backdrop" onMouseDown={() => finish(null)}>
      <div className="palette prompt-form" onMouseDown={(e) => e.stopPropagation()} role="dialog" aria-label="Prompt input">
        {pending.questions.map((q, i) => (
          <label key={q}>
            <span>{q}</span>
            <input
              autoFocus={i === 0}
              value={values[i] ?? ""}
              onChange={(e) => setValues((v) => v.map((x, j) => (j === i ? e.target.value : x)))}
              onKeyDown={(e) => {
                if (e.key === "Escape") finish(null);
                if (e.key === "Enter") {
                  e.preventDefault();
                  if (i === pending.questions.length - 1) finish(values);
                  else (e.currentTarget.closest(".prompt-form")?.querySelectorAll("input")[i + 1] as HTMLInputElement | undefined)?.focus();
                }
              }}
            />
          </label>
        ))}
        <div className="palette-hint">Enter to insert · Esc to cancel</div>
      </div>
    </div>
  );
}

export function SavePromptDialog() {
  const initial = useStore((s) => s.savePromptText);
  const existing = useStore((s) => s.config?.config.prompts) ?? NO_PROMPTS;
  const [name, setName] = useState("");
  const [text, setText] = useState(initial);
  const [submit, setSubmit] = useState(false);
  const [err, setErr] = useState("");
  const replacing = existing.some((p) => p.name === name.trim());
  const save = async () => {
    if (!name.trim() || !text) return;
    try {
      await savePrompt({ name, text, submit });
      await import("../lib/actions").then((m) => m.refreshCommands());
      closeOverlay();
    } catch (e) {
      setErr(String(e));
    }
  };
  return (
    <div className="overlay-backdrop" onMouseDown={closeOverlay}>
      <div className="palette prompt-form wide" onMouseDown={(e) => e.stopPropagation()} role="dialog" aria-label="Save prompt">
        <label>
          <span>Name</span>
          <input autoFocus value={name} placeholder="e.g. Review this diff" onChange={(e) => setName(e.target.value)} onKeyDown={(e) => e.key === "Escape" && closeOverlay()} />
        </label>
        <label>
          <span>Text</span>
          <textarea rows={8} spellCheck={false} value={text} onChange={(e) => setText(e.target.value)} onKeyDown={(e) => {
            if (e.key === "Escape") closeOverlay();
            if (e.key === "Enter" && e.ctrlKey) void save();
          }} />
        </label>
        <label className="row">
          <input type="checkbox" checked={submit} onChange={(e) => setSubmit(e.target.checked)} /> Press Enter after inserting (send it)
        </label>
        {err && <div className="set-error">{err}</div>}
        <div className="prompt-actions">
          <span className="palette-hint">{"{selection} {clipboard} {cwd} {branch} {date} {input:Question}"} are filled in when used.</span>
          <button onClick={closeOverlay}>Cancel</button>
          <button className="primary" disabled={!name.trim() || !text} onClick={() => void save()}>
            {replacing ? "Replace" : "Save"}
          </button>
        </div>
      </div>
    </div>
  );
}

// ---------------------------------------------------------------- search all panes

interface Hit {
  pane: Id;
  row: number;
  col: number;
  len: number;
  line: string;
  start: number;
}

function paneTitle(m: Model, pane: Id): string {
  for (const w of m.workspaces) {
    for (const s of w.surfaces) {
      if (panesOf(s.root).includes(pane)) return `${w.name} › ${paneLabel(m.panes[pane]) ?? "Terminal"}`;
    }
  }
  return paneLabel(m.panes[pane]) ?? "Terminal";
}

const MAX_HITS = 500;

function searchTerminals(query: string, opts: { caseSensitive: boolean; regex: boolean }): { hits: Hit[]; truncated: boolean; error?: string } {
  let re: RegExp;
  try {
    re = new RegExp(opts.regex ? query : query.replace(/[.*+?^${}()|[\]\\]/g, "\\$&"), opts.caseSensitive ? "g" : "gi");
  } catch (e) {
    return { hits: [], truncated: false, error: String(e).replace(/^SyntaxError: /, "") };
  }
  const hits: Hit[] = [];
  const panes = st().model.panes;
  for (const [id, e] of allTerminals()) {
    if (!panes[id]) continue;
    const buf = e.term.buffer.active;
    const cols = e.term.cols;
    // logical lines: a row and the rows wrapped after it
    for (let y = 0; y < buf.length; ) {
      const first = y;
      let text = buf.getLine(y)?.translateToString(true) ?? "";
      y++;
      while (y < buf.length && buf.getLine(y)?.isWrapped) {
        text = text.padEnd((y - first) * cols, " ") + (buf.getLine(y)?.translateToString(true) ?? "");
        y++;
      }
      if (!text) continue;
      re.lastIndex = 0;
      let m: RegExpExecArray | null;
      while ((m = re.exec(text))) {
        if (!m[0].length) {
          re.lastIndex++;
          continue;
        }
        hits.push({ pane: id, row: first + Math.floor(m.index / cols), col: m.index % cols, len: m[0].length, line: text, start: m.index });
        if (hits.length >= MAX_HITS) return { hits, truncated: true };
      }
    }
  }
  return { hits, truncated: false };
}

function snippet(h: Hit) {
  const from = Math.max(0, h.start - 40);
  const pre = (from > 0 ? "…" : "") + h.line.slice(from, h.start).trimStart();
  const match = h.line.slice(h.start, h.start + h.len);
  const post = h.line.slice(h.start + h.len, h.start + h.len + 80).trimEnd();
  return (
    <>
      {pre}
      <mark>{match}</mark>
      {post}
    </>
  );
}

export function SearchAllPanes() {
  const model = useStore((s) => s.model);
  const [q, setQ] = useState("");
  const [opts, setOpts] = useState({ caseSensitive: false, regex: false });
  const [res, setRes] = useState<ReturnType<typeof searchTerminals>>({ hits: [], truncated: false });
  const [sel, setSel] = useState(0);
  const list = useRef<HTMLDivElement>(null);
  useEffect(() => {
    if (q.length < 2) {
      setRes({ hits: [], truncated: false });
      return;
    }
    const t = setTimeout(() => {
      setRes(searchTerminals(q, opts));
      setSel(0);
    }, 180);
    return () => clearTimeout(t);
  }, [q, opts]);
  useEffect(() => {
    list.current?.querySelector(".sel")?.scrollIntoView({ block: "nearest" });
  }, [sel]);
  const open = async (h: Hit | undefined) => {
    if (!h) return;
    closeOverlay();
    await api.focusPane(h.pane);
    // after the pane is on screen
    setTimeout(() => {
      const e = terminalEntry(h.pane);
      if (!e) return;
      e.term.scrollToLine(Math.max(0, h.row - Math.floor(e.term.rows / 3)));
      e.term.select(h.col, h.row, h.len);
      focusTerminal(h.pane);
    }, 120);
  };
  let lastPane: Id | null = null;
  return (
    <div className="overlay-backdrop" onMouseDown={closeOverlay}>
      <div className="palette search-all" onMouseDown={(e) => e.stopPropagation()} role="dialog" aria-label="Search all panes">
        <div className="search-all-bar">
          <input
            autoFocus
            placeholder="Search the scrollback of every terminal…"
            value={q}
            onChange={(e) => setQ(e.target.value)}
            onKeyDown={(e) => {
              if (e.key === "Escape") closeOverlay();
              else if (e.key === "ArrowDown") { e.preventDefault(); setSel((s) => Math.min(res.hits.length - 1, s + 1)); }
              else if (e.key === "ArrowUp") { e.preventDefault(); setSel((s) => Math.max(0, s - 1)); }
              else if (e.key === "Enter") void open(res.hits[sel]);
            }}
          />
          <button className={opts.caseSensitive ? "on" : ""} title="Match case" onClick={() => setOpts((o) => ({ ...o, caseSensitive: !o.caseSensitive }))}>Aa</button>
          <button className={opts.regex ? "on" : ""} title="Regex" onClick={() => setOpts((o) => ({ ...o, regex: !o.regex }))}>.*</button>
        </div>
        <div className="palette-list" ref={list}>
          {res.hits.map((h, i) => {
            const header = h.pane !== lastPane ? paneTitle(model, h.pane) : null;
            lastPane = h.pane;
            return (
              <div key={`${h.pane}-${h.row}-${h.col}-${i}`}>
                {header && <div className="search-all-pane">{header}</div>}
                <div className={`palette-item search-hit ${i === sel ? "sel" : ""}`} onMouseEnter={() => setSel(i)} onClick={() => void open(h)}>
                  <span className="mono">{snippet(h)}</span>
                </div>
              </div>
            );
          })}
          {q.length >= 2 && !res.error && res.hits.length === 0 && <div className="palette-empty">No matches in any terminal</div>}
          {res.error && <div className="palette-empty">{res.error}</div>}
        </div>
        <div className="palette-hint">
          {res.hits.length > 0 && `${res.hits.length}${res.truncated ? "+" : ""} matches · `}Enter to jump there
        </div>
      </div>
    </div>
  );
}

// ---------------------------------------------------------------- command history

function clock(t?: number) {
  return t ? new Date(t).toLocaleTimeString([], { hour: "2-digit", minute: "2-digit", second: "2-digit" }) : "";
}

function duration(m: CommandMark) {
  if (!m.started || !m.ended) return m.started && !m.end ? "running" : "";
  const ms = m.ended - m.started;
  if (ms < 1000) return `${ms} ms`;
  if (ms < 60_000) return `${(ms / 1000).toFixed(1)} s`;
  return `${Math.floor(ms / 60_000)}m ${Math.round((ms % 60_000) / 1000)}s`;
}

export function HistoryPanel() {
  const paneId = useStore((s) => s.historyPane ?? focusedPane(s.model)?.id ?? null);
  const pane = useStore((s) => (paneId ? s.model.panes[paneId] : undefined));
  const entry = paneId ? terminalEntry(paneId) : undefined;
  const [tick, setTick] = useState(0);
  const [filter, setFilter] = useState("");
  const [sel, setSel] = useState<number | null>(null);
  useEffect(() => {
    if (!entry) return;
    return onMarksChanged(entry.term, () => setTick((t) => t + 1));
  }, [entry]);
  // durations of running commands
  useEffect(() => {
    const t = setInterval(() => setTick((x) => x + 1), 1000);
    return () => clearInterval(t);
  }, []);
  const cmds = useMemo(() => {
    if (!entry) return [];
    const all = commandsOf(entry.term).slice().reverse();
    const f = filter.trim().toLowerCase();
    return f ? all.filter((c) => c.command.toLowerCase().includes(f)) : all;
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [entry, tick, filter]);
  const isTerminal = pane?.kind.type === "terminal";
  const copy = (text: string) => void navigator.clipboard.writeText(text);
  const rerun = (c: CommandMark) => {
    if (!paneId || !c.command) return;
    void api.ptyWrite(paneId, c.command.replace(/\n/g, "\r") + "\r");
    focusTerminal(paneId);
  };
  return (
    <aside className="history-panel" aria-label="Command history">
      <div className="history-head">
        <b>Commands</b>
        <span className="set-hint">{pane ? paneLabel(pane) : ""}</span>
        <button title="Close (Esc)" onClick={closeOverlay}>×</button>
      </div>
      <input
        className="history-filter"
        placeholder="Filter commands"
        value={filter}
        autoFocus
        onChange={(e) => setFilter(e.target.value)}
        onKeyDown={(e) => e.key === "Escape" && closeOverlay()}
      />
      <div className="history-list">
        {!isTerminal && <div className="set-hint">Focus a terminal to see its commands.</div>}
        {isTerminal && cmds.length === 0 && (
          <div className="set-hint">
            No commands yet. The timeline comes from shell-integration marks (OSC 133), which Hivetty adds to PowerShell, and to bash in WSL. Run a command to see it here.
          </div>
        )}
        {entry &&
          cmds.map((c) => {
            const failed = c.exitCode !== undefined && c.exitCode !== 0;
            return (
              <div
                key={c.id}
                className={`history-item ${sel === c.id ? "sel" : ""} ${failed ? "failed" : ""}`}
                onClick={() => {
                  setSel(c.id);
                  revealCommand(entry.term, c);
                }}
                title="Show this command and select its output"
              >
                <span className={`history-status ${failed ? "bad" : c.end ? "ok" : "run"}`} aria-label={failed ? `exit ${c.exitCode}` : c.end ? "succeeded" : "running"}>
                  {failed ? c.exitCode : c.end ? "✓" : "…"}
                </span>
                <div className="history-body">
                  <div className="history-cmd mono">{c.command || <i>(command)</i>}</div>
                  <div className="history-meta">
                    {clock(c.started)} {duration(c) && `· ${duration(c)}`}
                  </div>
                </div>
                <div className="history-actions" onClick={(e) => e.stopPropagation()}>
                  <button title="Copy output" onClick={() => copy(outputText(entry.term, c))}>Output</button>
                  <button title="Copy command" onClick={() => copy(c.command)}>Copy</button>
                  <button title="Run again" onClick={() => rerun(c)}>Run</button>
                </div>
              </div>
            );
          })}
      </div>
      <div className="history-foot set-hint">Ctrl+Shift+↑/↓ jumps between commands in the terminal.</div>
    </aside>
  );
}

// ---------------------------------------------------------------- replay

export function ReplayViewer() {
  const path = useStore((s) => s.replayPath);
  const host = useRef<HTMLDivElement>(null);
  const [cast, setCast] = useState<Cast | null>(null);
  const [err, setErr] = useState("");
  const [playing, setPlaying] = useState(true);
  const [ready, setReady] = useState(false);
  const [speed, setSpeed] = useState(1);
  const [pos, setPos] = useState(0); // compressed seconds
  const term = useRef<Terminal | null>(null);
  const idx = useRef(0);
  const times = useMemo(() => (cast ? compressTimes(cast.events) : []), [cast]);
  const total = times.length ? times[times.length - 1] : 0;

  useEffect(() => {
    if (!path) return;
    api
      .recordRead(path)
      .then((t) => setCast(parseCast(t)))
      .catch((e) => setErr(String(e)));
  }, [path]);

  useEffect(() => {
    if (!cast || !host.current) return;
    const s = termSettings();
    const t = new Terminal({ cols: cast.cols, rows: cast.rows, fontFamily: s.fontFamily, fontSize: s.fontSize, lineHeight: s.lineHeight, theme: s.theme, scrollback: 5000, disableStdin: true, cursorBlink: false, allowProposedApi: true });
    t.open(host.current);
    // the same renderer as the panes (the image layer sits on it the same way)
    try {
      t.loadAddon(new WebglAddon());
    } catch {
      /* DOM renderer */
    }
    let gone = false;
    // images (Sixel) first, so the recording's layout matches what was on screen
    void loadImageSupport(t)
      .catch(() => {})
      .then(() => {
        if (gone) return;
        term.current = t;
        idx.current = 0;
        setPos(0);
        setReady(true);
      });
    return () => {
      gone = true;
      t.dispose();
      term.current = null;
      setReady(false);
    };
  }, [cast]);

  // apply events up to compressed time `to`
  const advance = (to: number) => {
    const t = term.current;
    if (!t || !cast) return;
    let chunk = "";
    while (idx.current < cast.events.length && times[idx.current] <= to) {
      const [, code, data] = cast.events[idx.current];
      if (code === "o") chunk += data;
      else if (code === "r") {
        if (chunk) t.write(chunk);
        chunk = "";
        const [c, r] = data.split("x").map(Number);
        if (c > 0 && r > 0) t.resize(c, r);
      }
      idx.current++;
    }
    if (chunk) t.write(chunk);
  };

  const posRef = useRef(0);
  posRef.current = pos;
  useEffect(() => {
    if (!playing || !cast || !ready) return;
    let last = performance.now();
    let raf = 0;
    const step = (now: number) => {
      const dt = ((now - last) / 1000) * speed;
      last = now;
      const next = Math.min(total, posRef.current + dt);
      posRef.current = next;
      advance(next);
      setPos(next);
      if (next >= total) {
        setPlaying(false);
        return;
      }
      raf = requestAnimationFrame(step);
    };
    raf = requestAnimationFrame(step);
    return () => cancelAnimationFrame(raf);
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [playing, speed, cast, total, ready]);

  const seek = (to: number) => {
    const t = term.current;
    if (!t || !cast) return;
    t.reset();
    t.resize(cast.cols, cast.rows);
    idx.current = 0;
    advance(to);
    posRef.current = to;
    setPos(to);
  };

  const fmt = (s: number) => `${Math.floor(s / 60)}:${String(Math.floor(s % 60)).padStart(2, "0")}`;
  const close = () => st().set({ overlay: null, replayPath: null });
  return (
    <div
      className="overlay-backdrop"
      onMouseDown={close}
      onKeyDown={(e) => {
        if (e.key === "Escape") close();
        if (e.key === " ") {
          e.preventDefault();
          if (pos >= total) seek(0);
          setPlaying((p) => !p);
        }
      }}
      tabIndex={-1}
    >
      <div className="replay" onMouseDown={(e) => e.stopPropagation()} role="dialog" aria-label="Replay recording">
        <div className="replay-head">
          <b>{cast?.title || "Recording"}</b>
          <span className="set-hint mono">{path}</span>
          <button onClick={() => path && api.revealPath(path)}>Show file</button>
          <button title="Close (Esc)" onClick={close}>×</button>
        </div>
        {err ? <div className="set-error">{err}</div> : <div className="replay-screen" ref={host} />}
        <div className="replay-controls">
          <button
            autoFocus
            onClick={() => {
              if (pos >= total) seek(0);
              setPlaying((p) => !p);
            }}
          >
            {playing ? "Pause" : pos >= total && total > 0 ? "Replay" : "Play"}
          </button>
          <input type="range" min={0} max={total || 1} step={0.05} value={pos} onChange={(e) => seek(Number(e.target.value))} aria-label="Position" />
          <span className="mono">
            {fmt(pos)} / {fmt(total)}
          </span>
          <select value={speed} onChange={(e) => setSpeed(Number(e.target.value))} aria-label="Speed">
            {[0.5, 1, 2, 4, 8].map((s) => (
              <option key={s} value={s}>
                {s}×
              </option>
            ))}
          </select>
        </div>
        <div className="palette-hint">Pauses longer than {IDLE_CAP} s are shortened. Share the .cast file with asciinema (asciinema play, asciinema.org).</div>
      </div>
    </div>
  );
}
