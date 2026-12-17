import { useCallback, useEffect, useMemo, useRef, useState } from "react";
import type { DiffHunk, FileDiff, Id, Loc, Pane, RepoDiff } from "../types";
import { api } from "../lib/api";
import { basename, paneLabel, panesOf, useStore } from "../state/store";
import { agentLabel, agentTarget, STATE_LABELS } from "../lib/agents";

type Section = "unstaged" | "staged" | "untracked";
const POLL_MS = 2000;
/** Files with more changed lines than this start collapsed. */
const BIG = 300;

const SECTION_TITLES: Record<Section, string> = { unstaged: "Changes", staged: "Staged", untracked: "Untracked" };
const STATUS_LETTER: Record<FileDiff["status"], string> = { modified: "M", added: "A", deleted: "D", renamed: "R", untracked: "U" };

/** The working-tree diff of a repository: updates as an agent edits, with stage / unstage /
 * revert per hunk or file, and "send this hunk to the agent with a comment". */
export function DiffPane({ pane, focused, multi }: { pane: Pane; focused: boolean; multi: boolean }) {
  const root = pane.kind.type === "diff" ? pane.kind.root : "";
  const flash = useStore((s) => s.flashPane === pane.id);
  const [diff, setDiff] = useState<RepoDiff | null>(null);
  const [error, setError] = useState<string | null>(null);
  const [busy, setBusy] = useState(false);
  const [notice, setNotice] = useState<string | null>(null);
  const [loc, setLoc] = useState<Loc | null>(null);
  const [showLoc, setShowLoc] = useState(false);
  const [collapsed, setCollapsed] = useState<Record<string, boolean>>({});
  const sig = useRef("");

  const load = useCallback(async () => {
    try {
      const d = await api.gitDiff(root);
      setError(null);
      if (d.sig !== sig.current) {
        sig.current = d.sig;
        setDiff(d);
      }
    } catch (e) {
      setError(String(e));
    }
  }, [root]);

  useEffect(() => {
    sig.current = "";
    setDiff(null);
    void load();
    const t = setInterval(() => !document.hidden && void load(), POLL_MS);
    return () => clearInterval(t);
  }, [load]);

  useEffect(() => {
    let live = true;
    api.locCount(root).then((l) => live && setLoc(l)).catch(() => live && setLoc(null));
    return () => {
      live = false;
    };
  }, [root, diff?.sig]);

  const say = (msg: string) => {
    setNotice(msg);
    setTimeout(() => setNotice((n) => (n === msg ? null : n)), 4000);
  };

  const act = async (section: Section, path: string, hunk: number | null, action: "stage" | "unstage" | "revert") => {
    if (!diff || busy) return;
    setBusy(true);
    try {
      await api.gitAct(diff.root, diff.sig, section, path, hunk, action);
    } catch (e) {
      say(String(e));
    } finally {
      setBusy(false);
      await load();
    }
  };

  // the agent to send hunks to: a terminal in this workspace
  const model = useStore((s) => s.model);
  const ws = model.workspaces.find((w) => w.surfaces.some((s) => panesOf(s.root).includes(pane.id)));
  const terminals = useMemo(
    () => (ws ? ws.surfaces.flatMap((s) => panesOf(s.root)).map((p) => model.panes[p]).filter((p): p is Pane => !!p && p.kind.type === "terminal" && !p.exited) : []),
    [ws, model.panes],
  );
  const [target, setTarget] = useState<Id | null>(null);
  const targetPane = terminals.find((p) => p.id === target) ?? agentTarget(model, ws);

  const send = async (file: FileDiff, h: DiffHunk, comment: string) => {
    if (!targetPane) {
      say("No terminal in this workspace to send it to.");
      return false;
    }
    const lines = rangeOf(h);
    const text = `In ${file.path} (${lines}):\n\`\`\`diff\n${h.header}\n${h.lines.join("\n")}\n\`\`\`\n${comment.trim()}`;
    try {
      await api.ptyPaste(targetPane.id, text, true);
      say(`Sent to ${paneLabel(targetPane) ?? "the terminal"}`);
      return true;
    } catch (e) {
      say(String(e));
      return false;
    }
  };

  const files = diff ? diff.unstaged.length + diff.staged.length + diff.untracked.length : 0;
  const adds = diff ? [...diff.unstaged, ...diff.untracked].reduce((n, f) => n + f.additions, 0) : 0;
  const dels = diff ? diff.unstaged.reduce((n, f) => n + f.deletions, 0) : 0;
  const cls = ["pane", "diff-pane", focused && multi ? "focused" : "", flash ? "flash" : ""].join(" ");

  return (
    <div className={cls} data-pane-id={pane.id} tabIndex={0} aria-label={`Changes in ${basename(root)}`} onMouseDown={() => !focused && api.focusPane(pane.id)}>
      <div className="media-bar diff-bar">
        <span className="media-name" title={root}>{basename(root)}</span>
        {diff && <span className="chip branch">{diff.branch}</span>}
        <span className="media-meta">
          {diff && (files ? <>{files} file{files === 1 ? "" : "s"} <span className="add">+{adds}</span> <span className="del">−{dels}</span></> : "clean")}
        </span>
        <span className="media-spacer" />
        {loc && (
          <button className="loc-btn" title="Lines of code in this project (non-blank lines in tracked source files)" onClick={() => setShowLoc((v) => !v)} aria-expanded={showLoc}>
            {loc.total.toLocaleString()} LOC
          </button>
        )}
        <label className="diff-target" title="Where “Send to agent” pastes the hunk">
          <select aria-label="Send hunks to" value={targetPane?.id ?? ""} onChange={(e) => setTarget(e.target.value || null)}>
            {terminals.length === 0 && <option value="">no terminal</option>}
            {terminals.map((t) => (
              <option key={t.id} value={t.id}>
                {t.status ? `${agentLabel(t.status.agent)} · ${STATE_LABELS[t.status.state]}` : t.agent ? agentLabel(t.agent.agent) : paneLabel(t)}
              </option>
            ))}
          </select>
        </label>
        <button title="Refresh" aria-label="Refresh" onClick={() => { sig.current = ""; void load(); }}>⟳</button>
        <button title="Close (Ctrl+Shift+W)" aria-label="Close diff pane" onClick={() => api.closePane(pane.id)}>×</button>
      </div>
      {showLoc && loc && (
        <div className="loc-pop">
          <div className="loc-head">{loc.total.toLocaleString()} lines in {loc.files.toLocaleString()} files</div>
          {loc.languages.slice(0, 14).map(([lang, lines, n]) => (
            <div key={lang} className="loc-row">
              <span>{lang}</span>
              <span className="loc-bar"><span style={{ width: `${Math.max(2, (lines / Math.max(1, loc.total)) * 100)}%` }} /></span>
              <span className="num">{lines.toLocaleString()}</span>
              <span className="num dim">{n}</span>
            </div>
          ))}
        </div>
      )}
      {notice && <div className="diff-notice" role="status">{notice}</div>}
      <div className="diff-body">
        {error ? (
          <div className="media-missing"><p>{error}</p></div>
        ) : !diff ? (
          <div className="media-missing dim">Reading changes…</div>
        ) : files === 0 ? (
          <div className="media-missing"><p>Working tree clean.</p><p className="dim">Edits show up here as they happen.</p></div>
        ) : (
          (["unstaged", "staged", "untracked"] as Section[]).map((sec) =>
            diff[sec].length === 0 ? null : (
              <section key={sec} className="diff-section">
                <h3>
                  {SECTION_TITLES[sec]} <span className="dim">{diff[sec].length}</span>
                </h3>
                {diff[sec].map((f) => {
                  const key = `${sec}:${f.path}`;
                  const isCollapsed = collapsed[key] ?? (sec === "untracked" || f.additions + f.deletions > BIG);
                  return (
                    <FileView
                      key={key}
                      file={f}
                      section={sec}
                      collapsed={isCollapsed}
                      busy={busy}
                      onToggle={() => setCollapsed((c) => ({ ...c, [key]: !isCollapsed }))}
                      onAct={(hunk, action) => act(sec, f.path, hunk, action)}
                      onSend={(h, comment) => send(f, h, comment)}
                      canSend={!!targetPane}
                    />
                  );
                })}
              </section>
            ),
          )
        )}
      </div>
    </div>
  );
}

function rangeOf(h: DiffHunk): string {
  const n = h.lines.filter((l) => l[0] !== "-" && l[0] !== "\\").length;
  return n <= 1 ? `line ${h.new_start}` : `lines ${h.new_start}–${h.new_start + n - 1}`;
}

/** A button that asks for a second click before doing something destructive. */
function ConfirmButton({ label, confirm, onConfirm, disabled }: { label: string; confirm: string; onConfirm: () => void; disabled?: boolean }) {
  const [armed, setArmed] = useState(false);
  useEffect(() => {
    if (!armed) return;
    const t = setTimeout(() => setArmed(false), 3000);
    return () => clearTimeout(t);
  }, [armed]);
  return (
    <button
      className={armed ? "danger armed" : "danger"}
      disabled={disabled}
      onClick={(e) => {
        e.stopPropagation();
        if (armed) {
          setArmed(false);
          onConfirm();
        } else setArmed(true);
      }}
    >
      {armed ? confirm : label}
    </button>
  );
}

function FileView({
  file,
  section,
  collapsed,
  busy,
  onToggle,
  onAct,
  onSend,
  canSend,
}: {
  file: FileDiff;
  section: Section;
  collapsed: boolean;
  busy: boolean;
  onToggle: () => void;
  onAct: (hunk: number | null, action: "stage" | "unstage" | "revert") => void;
  onSend: (h: DiffHunk, comment: string) => Promise<boolean>;
  canSend: boolean;
}) {
  return (
    <div className="diff-file">
      <div className="diff-file-head" onClick={onToggle} role="button" aria-expanded={!collapsed}>
        <span className="caret">{collapsed ? "▸" : "▾"}</span>
        <span className={`st st-${file.status}`}>{STATUS_LETTER[file.status]}</span>
        <span className="diff-path" title={file.old_path ? `${file.old_path} → ${file.path}` : file.path}>
          {file.old_path ? <><span className="dim">{file.old_path} → </span>{file.path}</> : file.path}
        </span>
        <span className="add">+{file.additions}</span>
        {file.deletions > 0 && <span className="del">−{file.deletions}</span>}
        <span className="diff-actions" onClick={(e) => e.stopPropagation()}>
          {section === "staged" ? (
            <button disabled={busy} onClick={() => onAct(null, "unstage")}>Unstage</button>
          ) : (
            <>
              <button disabled={busy} onClick={() => onAct(null, "stage")}>Stage</button>
              {section === "unstaged" && file.status !== "added" && <ConfirmButton disabled={busy} label="Revert" confirm="Discard file?" onConfirm={() => onAct(null, "revert")} />}
            </>
          )}
        </span>
      </div>
      {!collapsed &&
        (file.binary ? (
          <div className="diff-binary dim">Binary file</div>
        ) : file.hunks.length === 0 ? (
          <div className="diff-binary dim">{file.status === "renamed" ? "Renamed, no content changes" : "No text changes"}</div>
        ) : (
          file.hunks.map((h, i) => (
            <HunkView key={`${h.header}:${i}`} hunk={h} section={section} busy={busy} onAct={(a) => onAct(i, a)} onSend={(c) => onSend(h, c)} canSend={canSend} />
          ))
        ))}
    </div>
  );
}

function HunkView({
  hunk,
  section,
  busy,
  onAct,
  onSend,
  canSend,
}: {
  hunk: DiffHunk;
  section: Section;
  busy: boolean;
  onAct: (a: "stage" | "unstage" | "revert") => void;
  onSend: (comment: string) => Promise<boolean>;
  canSend: boolean;
}) {
  const [commenting, setCommenting] = useState(false);
  const [comment, setComment] = useState("");
  const rows = useMemo(() => {
    let o = hunk.old_start;
    let n = hunk.new_start;
    return hunk.lines.map((l) => {
      const k = l[0];
      if (k === "+") return { k: "add", o: "", n: String(n++), t: l.slice(1) };
      if (k === "-") return { k: "del", o: String(o++), n: "", t: l.slice(1) };
      if (k === "\\") return { k: "meta", o: "", n: "", t: l.slice(1).trim() };
      return { k: "ctx", o: String(o++), n: String(n++), t: l.slice(1) };
    });
  }, [hunk]);
  const submit = async () => {
    if (await onSend(comment)) {
      setComment("");
      setCommenting(false);
    }
  };
  return (
    <div className="diff-hunk">
      <div className="diff-hunk-head">
        <code>{hunk.header}</code>
        <span className="diff-actions">
          {section === "unstaged" && (
            <>
              <button disabled={busy} onClick={() => onAct("stage")}>Stage hunk</button>
              <ConfirmButton disabled={busy} label="Revert" confirm="Discard hunk?" onConfirm={() => onAct("revert")} />
            </>
          )}
          {section === "staged" && <button disabled={busy} onClick={() => onAct("unstage")}>Unstage hunk</button>}
          <button className="send" disabled={!canSend} title={canSend ? "Paste this hunk into the agent's terminal with your comment" : "No terminal in this workspace"} onClick={() => setCommenting((v) => !v)}>
            Send to agent…
          </button>
        </span>
      </div>
      {commenting && (
        <div className="diff-comment">
          <textarea
            autoFocus
            rows={2}
            placeholder="What should the agent do about this? (Ctrl+Enter to send)"
            value={comment}
            onChange={(e) => setComment(e.target.value)}
            onKeyDown={(e) => {
              if (e.key === "Enter" && e.ctrlKey) {
                e.preventDefault();
                void submit();
              } else if (e.key === "Escape") setCommenting(false);
              e.stopPropagation();
            }}
          />
          <div className="diff-comment-actions">
            <button onClick={() => setCommenting(false)}>Cancel</button>
            <button className="primary" disabled={!comment.trim()} onClick={() => void submit()}>Send</button>
          </div>
        </div>
      )}
      <table className="diff-lines">
        <tbody>
          {rows.map((r, i) => (
            <tr key={i} className={r.k}>
              <td className="ln">{r.o}</td>
              <td className="ln">{r.n}</td>
              <td className="code">
                <span className="mark">{r.k === "add" ? "+" : r.k === "del" ? "−" : " "}</span>
                {r.t}
              </td>
            </tr>
          ))}
        </tbody>
      </table>
    </div>
  );
}
