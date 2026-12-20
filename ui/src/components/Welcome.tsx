// First-run welcome: finds Claude Code and Codex, offers to install Hivetty's notification hooks
// and to put the `hivetty` command on PATH, and shows the shortcuts worth knowing. Shown once
// (being shown counts, even if another dialog replaces it); reopen it from the command palette
// ("Welcome & Setup").
import { useEffect, useRef, useState } from "react";
import { api } from "../lib/api";
import { chordsFor, prettyChord } from "../lib/keymap";
import { useStore } from "../state/store";
import { closeOverlay } from "./Overlays";
import type { OnboardingAgent, OnboardingStatus } from "../types";

const MAIN_AGENTS: [string, string][] = [
  ["claude", "Claude Code"],
  ["codex", "Codex"],
];

const SHORTCUTS: [string, string][] = [
  ["palette.open", "Command palette"],
  ["workspace.new", "New workspace"],
  ["pane.splitRight", "Split right"],
  ["pane.splitDown", "Split down"],
  ["surface.new", "New tab"],
  ["notifications.jumpUnread", "Jump to what needs you"],
  ["agents.board", "Agent status board"],
  ["prompts.open", "Insert a saved prompt"],
  ["find.open", "Find in terminal"],
  ["settings.open", "Settings"],
];

const close = closeOverlay;

export function Welcome() {
  const [st, setSt] = useState<OnboardingStatus | null>(null);
  const [busy, setBusy] = useState<"hooks" | "path" | null>(null);
  const [msg, setMsg] = useState<{ text: string; error: boolean } | null>(null);
  const hotkey = useStore((s) => s.config?.config.window?.global_hotkey);
  const dialog = useRef<HTMLDivElement>(null);
  const refresh = () => api.onboardingStatus().then(setSt).catch((e) => setMsg({ text: String(e), error: true }));
  useEffect(() => {
    void refresh();
    void api.onboardingDone().catch(() => {});
    dialog.current?.focus({ preventScroll: true });
  }, []);

  const run = async (what: "hooks" | "path") => {
    setBusy(what);
    setMsg(null);
    try {
      const out = await (what === "hooks" ? api.onboardingHooksSetup() : api.onboardingPathSetup());
      setMsg({ text: out || "Done.", error: false });
    } catch (e) {
      setMsg({ text: String(e), error: true });
    }
    setBusy(null);
    await refresh();
  };

  const byId = new Map((st?.agents ?? []).map((a) => [a.id, a]));
  const main = MAIN_AGENTS.map(([id, label]): OnboardingAgent => byId.get(id) ?? { id, label, found: false, installed: false, file: "" });
  const others = (st?.agents ?? []).filter((a) => a.found && !MAIN_AGENTS.some(([id]) => id === a.id));
  const needsHooks = [...main, ...others].some((a) => a.found && !a.installed);

  return (
    <div className="overlay-backdrop" onMouseDown={close}>
      <div className="palette welcome" role="dialog" tabIndex={-1} ref={dialog} aria-label="Welcome to Hivetty" onMouseDown={(e) => e.stopPropagation()} onKeyDown={(e) => e.key === "Escape" && close()}>
        <div className="welcome-head">
          <h2>Welcome to Hivetty</h2>
          <p>A terminal for running coding agents side by side. Two quick checks, then you're set.</p>
        </div>

        <h3>Coding agents</h3>
        <p className="set-hint">With Hivetty's hooks installed, an agent that finishes or needs your input lights up its pane, tab and workspace, and can chime.</p>
        <div className="welcome-list">
          {[...main, ...others].map((a) => (
            <div key={a.id} className="welcome-row">
              <span className="welcome-name">{a.label}</span>
              {!st ? (
                <span className="dim">Checking…</span>
              ) : a.installed ? (
                <span className="welcome-ok">✓ Notifications on</span>
              ) : a.found ? (
                <span className="welcome-warn">Found, not hooked up</span>
              ) : (
                <span className="dim">Not installed</span>
              )}
            </div>
          ))}
        </div>
        <div className="set-actions">
          <button className={needsHooks ? "primary" : ""} disabled={!st || busy !== null || st.dev || !needsHooks} onClick={() => void run("hooks")}>
            {busy === "hooks" ? "Setting up…" : needsHooks ? "Set up agent notifications" : "All set"}
          </button>
          {st && !main.some((a) => a.found) && <span className="set-hint">Install Claude Code or Codex, then reopen this from the command palette (“Welcome & Setup”).</span>}
        </div>

        <h3>The hivetty command</h3>
        <p className="set-hint">
          Terminals inside Hivetty always have <code>hivetty</code> (split, notify, open, record…). Adding it to PATH makes it work in other terminals and scripts too.
        </p>
        <div className="welcome-list">
          <div className="welcome-row">
            <span className="welcome-name">
              <code>{st?.bin_dir ?? "hivetty"}</code>
            </span>
            {!st ? <span className="dim">Checking…</span> : !st.cli ? <span className="dim">Not installed with this build</span> : st.on_path ? <span className="welcome-ok">✓ On PATH</span> : <span className="welcome-warn">Not on PATH</span>}
          </div>
        </div>
        {st && st.cli && !st.on_path && (
          <div className="set-actions">
            <button disabled={busy !== null || st.dev} onClick={() => void run("path")}>
              {busy === "path" ? "Adding…" : "Add to PATH"}
            </button>
            <span className="set-hint">For your Windows account; programs started afterwards see it.</span>
          </div>
        )}
        {st?.dev && <div className="set-hint">Setup buttons are off in development and HIVETTY_HOME builds.</div>}
        {msg && <pre className={`welcome-out ${msg.error ? "err" : ""}`}>{msg.text}</pre>}

        <h3>Shortcuts worth knowing</h3>
        <div className="welcome-keys">
          {SHORTCUTS.map(([action, label]) => {
            const chord = chordsFor(action)[0];
            return chord ? (
              <div key={action} className="welcome-key">
                <kbd>{prettyChord(chord)}</kbd>
                <span>{label}</span>
              </div>
            ) : null;
          })}
          {hotkey && (
            <div className="welcome-key">
              <kbd>{prettyChord(hotkey.toLowerCase())}</kbd>
              <span>Show or hide Hivetty from any app</span>
            </div>
          )}
        </div>

        <div className="prompt-actions">
          <span className="palette-hint">Change shortcuts in Settings → Keyboard.</span>
          <button className="primary" onClick={close}>
            Get started
          </button>
        </div>
      </div>
    </div>
  );
}
