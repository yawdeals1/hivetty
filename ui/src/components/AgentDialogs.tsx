import { useEffect, useState } from "react";
import { api } from "../lib/api";
import { activeWorkspace, useStore } from "../state/store";
import { closeOverlay } from "./Overlays";
import type { WorktreeState, WorktreeSuggestion } from "../types";

const AGENTS: [string, string][] = [
  ["claude", "Claude Code"],
  ["codex", "Codex"],
  ["", "Just a shell"],
];

function useEscape(onClose: () => void) {
  useEffect(() => {
    const k = (e: KeyboardEvent) => {
      if (e.key === "Escape") {
        e.stopPropagation();
        onClose();
      }
    };
    window.addEventListener("keydown", k, true);
    return () => window.removeEventListener("keydown", k, true);
  }, [onClose]);
}

/** New branch + git worktree + workspace, with an agent started in it. */
export function NewAgentDialog() {
  const initial = useStore((s) => s.newAgentDir);
  const [dir, setDir] = useState(initial ?? "");
  const [agent, setAgent] = useState(() => localStorage.getItem("hivetty.newAgent.agent") ?? "claude");
  const [sug, setSug] = useState<WorktreeSuggestion | null>(null);
  const [branch, setBranch] = useState("");
  const [touched, setTouched] = useState(false);
  const [base, setBase] = useState("");
  const [error, setError] = useState<string | null>(null);
  const [busy, setBusy] = useState(false);
  useEscape(closeOverlay);

  useEffect(() => {
    if (!dir) return;
    let live = true;
    api
      .worktreeSuggest(dir, agent)
      .then((s) => {
        if (!live) return;
        setSug(s);
        setError(null);
        setBase((b) => b || s.base);
        if (!touched) setBranch(s.branch);
      })
      .catch((e) => live && (setSug(null), setError(String(e))));
    return () => {
      live = false;
    };
  }, [dir, agent, touched]);

  const pick = async () => {
    const d = await api.pickFolder("Repository for the agent", dir || undefined);
    if (d) {
      setDir(d);
      setBase("");
    }
  };

  const create = async () => {
    if (!sug || busy) return;
    setBusy(true);
    setError(null);
    try {
      localStorage.setItem("hivetty.newAgent.agent", agent);
      const source = activeWorkspace(useStore.getState().model)?.id;
      await api.worktreeCreate({ dir: sug.repo, branch: branch.trim(), base: base.trim() || undefined, agent, source });
      closeOverlay();
    } catch (e) {
      setError(String(e));
      setBusy(false);
    }
  };

  const target = sug ? `${sug.repo.replace(/[\\/][^\\/]+$/, "")}\\${sug.name}.worktrees\\${branch.trim().replace(/[^A-Za-z0-9._-]+/g, "-")}` : "";

  return (
    <div className="overlay-backdrop" onMouseDown={closeOverlay}>
      <form
        className="dialog"
        role="dialog"
        aria-label="New agent workspace"
        onMouseDown={(e) => e.stopPropagation()}
        onSubmit={(e) => {
          e.preventDefault();
          void create();
        }}
      >
        <h2>New agent workspace</h2>
        <p className="dim">A new branch in its own git worktree, so this agent never edits the same files as the others.</p>
        <label className="field">
          <span>Repository</span>
          <div className="row">
            <input value={sug?.repo ?? dir} onChange={(e) => setDir(e.target.value)} spellCheck={false} placeholder="C:\path\to\repo" />
            <button type="button" onClick={pick}>Browse…</button>
          </div>
        </label>
        <div className="field">
          <span>Start</span>
          <div className="seg" role="radiogroup">
            {AGENTS.map(([id, label]) => (
              <button type="button" key={id || "shell"} role="radio" aria-checked={agent === id} className={agent === id ? "on" : ""} onClick={() => setAgent(id)}>
                {label}
              </button>
            ))}
          </div>
        </div>
        <label className="field">
          <span>New branch</span>
          <input
            autoFocus
            value={branch}
            spellCheck={false}
            onChange={(e) => {
              setTouched(true);
              setBranch(e.target.value);
            }}
          />
        </label>
        <label className="field">
          <span>From</span>
          <input list="hv-branches" value={base} onChange={(e) => setBase(e.target.value)} spellCheck={false} />
          <datalist id="hv-branches">{sug?.branches.map((b) => <option key={b} value={b} />)}</datalist>
        </label>
        {target && <p className="dim small">Worktree: {target}</p>}
        {error && <p className="err">{error}</p>}
        <div className="dialog-actions">
          <button type="button" onClick={closeOverlay}>Cancel</button>
          <button type="submit" className="primary" disabled={!sug || !branch.trim() || busy}>
            {busy ? "Creating…" : "Create"}
          </button>
        </div>
      </form>
    </div>
  );
}

/** Close an agent workspace and delete its worktree (and branch), saying what would be lost. */
export function RemoveWorktreeDialog() {
  const wsId = useStore((s) => s.removeWorktree);
  const ws = useStore((s) => s.model.workspaces.find((w) => w.id === wsId));
  const [info, setInfo] = useState<WorktreeState | null>(null);
  const [deleteBranch, setDeleteBranch] = useState(false);
  const [error, setError] = useState<string | null>(null);
  const [busy, setBusy] = useState(false);
  useEscape(closeOverlay);

  useEffect(() => {
    if (!wsId) return;
    api
      .worktreeState(wsId)
      .then((i) => {
        setInfo(i);
        // a merged branch, or one with no commits, is safe to drop
        setDeleteBranch(i.merged || i.commits === 0);
      })
      .catch((e) => setError(String(e)));
  }, [wsId]);

  if (!ws?.worktree) {
    return (
      <div className="overlay-backdrop" onMouseDown={closeOverlay}>
        <div className="dialog" onMouseDown={(e) => e.stopPropagation()}>
          <p>That workspace is gone.</p>
          <div className="dialog-actions"><button onClick={closeOverlay}>Close</button></div>
        </div>
      </div>
    );
  }

  const remove = async () => {
    if (!wsId || busy) return;
    setBusy(true);
    setError(null);
    try {
      await api.worktreeRemove(wsId, deleteBranch, (info?.changed ?? 0) > 0);
      closeOverlay();
    } catch (e) {
      setError(String(e));
      setBusy(false);
    }
  };

  const lost = info && info.changed > 0;
  const unmerged = info && info.commits > 0 && !info.merged;

  return (
    <div className="overlay-backdrop" onMouseDown={closeOverlay}>
      <div className="dialog" role="alertdialog" aria-label="Remove worktree" onMouseDown={(e) => e.stopPropagation()}>
        <h2>Remove {ws.worktree.branch}?</h2>
        <p className="dim">Closes the workspace “{ws.name}” (ending its terminals) and deletes the worktree folder.</p>
        <p className="small mono">{ws.worktree.path}</p>
        {!info && !error && <p className="dim">Checking for unsaved work…</p>}
        {info && (
          <ul className="wt-facts">
            <li className={lost ? "bad" : "good"}>{lost ? `${info.changed} file${info.changed === 1 ? " has" : "s have"} uncommitted changes — they will be lost` : "No uncommitted changes"}</li>
            <li className={unmerged && deleteBranch ? "bad" : ""}>
              {info.commits === 0 ? "No new commits on the branch" : `${info.commits} commit${info.commits === 1 ? "" : "s"} on the branch, ${info.merged ? `merged into ${info.main_branch}` : `not merged into ${info.main_branch || "the main checkout"}`}`}
            </li>
          </ul>
        )}
        <label className="check">
          <input type="checkbox" checked={deleteBranch} onChange={(e) => setDeleteBranch(e.target.checked)} />
          Also delete the branch {ws.worktree.branch}
          {unmerged && deleteBranch && <span className="err"> (its commits will only be in the reflog)</span>}
        </label>
        {error && <p className="err">{error}</p>}
        <div className="dialog-actions">
          <button onClick={closeOverlay}>Cancel</button>
          <button className="danger-solid" disabled={!info || busy} onClick={() => void remove()}>
            {busy ? "Removing…" : lost ? "Discard changes and remove" : "Remove"}
          </button>
        </div>
      </div>
    </div>
  );
}
