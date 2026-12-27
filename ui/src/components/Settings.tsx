import { useEffect, useMemo, useRef, useState } from "react";
import { api } from "../lib/api";
import { buildActions } from "../lib/actions";
import { chordOf, currentBindings, defaultBindings, normalizeChord, prettyChord, setSuspended } from "../lib/keymap";
import { useStore } from "../state/store";
import { closeOverlay } from "./Overlays";
import { checkForUpdates, installUpdate } from "../lib/updates";
import { fromTerminal, MATCH_TERMINAL, UI_THEMES, type UiTheme } from "../lib/uithemes";
import { pickTheme } from "../lib/termutil";
import type { AccountStatus, AccountTool, CommandTarget, Config, CustomCommand, HostStatus, NotificationsConfig, NotifyEvents, Prompt, Theme } from "../types";
import { TemplatesSection } from "./Templates";
import { parseHhmm } from "../lib/termutil";

export type Section = "appearance" | "terminal" | "notifications" | "shells" | "accounts" | "session" | "keyboard" | "commands" | "prompts" | "templates" | "updates";

const SECTIONS: [Section, string][] = [
  ["appearance", "Appearance"],
  ["terminal", "Terminal"],
  ["notifications", "Notifications"],
  ["shells", "Shells"],
  ["accounts", "Accounts"],
  ["session", "Session"],
  ["keyboard", "Keyboard"],
  ["commands", "Commands"],
  ["prompts", "Prompts"],
  ["templates", "Templates"],
  ["updates", "Updates"],
];

/** Text/number input that commits on blur or Enter (so typing doesn't rewrite the file per key). */
function Field({ value, onCommit, type = "text", placeholder, min, max, step, wide }: {
  value: string | number;
  onCommit: (v: string) => void;
  type?: "text" | "number";
  placeholder?: string;
  min?: number;
  max?: number;
  step?: number;
  wide?: boolean;
}) {
  const [draft, setDraft] = useState(String(value));
  useEffect(() => setDraft(String(value)), [value]);
  const commit = () => {
    if (draft !== String(value)) onCommit(draft);
  };
  return (
    <input
      className={wide ? "wide" : ""}
      type={type}
      value={draft}
      min={min}
      max={max}
      step={step}
      placeholder={placeholder}
      spellCheck={false}
      onChange={(e) => setDraft(e.target.value)}
      onBlur={commit}
      onKeyDown={(e) => {
        if (e.key === "Enter") commit();
        if (e.key === "Escape") {
          setDraft(String(value));
          e.stopPropagation();
        }
      }}
    />
  );
}

function Row({ label, hint, children }: { label: string; hint?: string; children: React.ReactNode }) {
  return (
    <div className="set-row">
      <div className="set-label">
        <div>{label}</div>
        {hint && <div className="set-hint">{hint}</div>}
      </div>
      <div className="set-control">{children}</div>
    </div>
  );
}

function Toggle({ checked, onChange }: { checked: boolean; onChange: (v: boolean) => void }) {
  return (
    <button role="switch" aria-checked={checked} className={`switch ${checked ? "on" : ""}`} onClick={() => onChange(!checked)}>
      <span />
    </button>
  );
}

const num = (s: string) => {
  const n = Number(s);
  return Number.isFinite(n) ? n : undefined;
};

export function Settings() {
  const cs = useStore((s) => s.config);
  const [section, setSectionState] = useState<Section>(() => useStore.getState().settingsSection ?? "appearance");
  const setSection = (s: Section) => {
    setSectionState(s);
    useStore.getState().set({ settingsSection: null });
  };
  const [error, setError] = useState<string | null>(null);
  const dialog = useRef<HTMLDivElement>(null);
  // Focus the dialog itself (not the first nav item) so Escape works without a focus ring.
  useEffect(() => dialog.current?.focus({ preventScroll: true }), [cs !== null]);
  if (!cs) return null;
  const c = cs.config;
  const save = (path: string[], value: unknown) =>
    api
      .configSet(path, value)
      .then(() => setError(null))
      .catch((e) => setError(String(e)));

  return (
    <div className="overlay-backdrop" onMouseDown={closeOverlay}>
      <div
        className="settings"
        role="dialog"
        tabIndex={-1}
        ref={dialog}
        aria-label="Settings"
        onMouseDown={(e) => e.stopPropagation()}
        onKeyDown={(e) => {
          if (e.key === "Escape") closeOverlay();
        }}
      >
        <nav className="set-nav">
          <div className="set-title">Settings</div>
          {SECTIONS.map(([id, name]) => (
            <button key={id} className={section === id ? "on" : ""} aria-current={section === id ? "page" : undefined} onClick={() => setSection(id)}>
              {name}
            </button>
          ))}
          <div className="set-file">
            <button onClick={() => api.configOpen()} title={cs.path}>
              Edit hivetty.json
            </button>
          </div>
        </nav>
        <div className="set-body">
          {(cs.error || error || cs.warnings.length > 0) && (
            <div className="set-problems">
              {cs.error && <div className="err">Settings file error (previous settings kept): {cs.error}</div>}
              {error && <div className="err">{error}</div>}
              {cs.warnings.map((w) => (
                <div key={w}>⚠ {w}</div>
              ))}
            </div>
          )}
          {section === "appearance" && <Appearance c={c} builtin={cs.builtin_themes} save={save} />}
          {section === "terminal" && <TerminalSection c={c} save={save} />}
          {section === "notifications" && <NotificationsSection c={c} save={save} />}
          {section === "templates" && <TemplatesSection />}
          {section === "shells" && <Shells c={c} save={save} />}
          {section === "accounts" && <AccountsSection c={c} save={save} />}
          {section === "session" && <SessionSection c={c} save={save} />}
          {section === "keyboard" && <Keyboard c={c} save={save} />}
          {section === "commands" && <Commands c={c} save={save} />}
          {section === "prompts" && <PromptsSection c={c} save={save} />}
          {section === "updates" && <UpdatesSection c={c} save={save} />}
        </div>
        <button className="set-close" title="Close (Esc)" aria-label="Close settings" onClick={closeOverlay}>
          <svg width="12" height="12" viewBox="0 0 12 12" aria-hidden="true">
            <path d="M2 2l8 8M10 2l-8 8" stroke="currentColor" strokeWidth="1.5" strokeLinecap="round" />
          </svg>
        </button>
      </div>
    </div>
  );
}

type Save = (path: string[], value: unknown) => Promise<unknown>;

function Swatch({ t, active, onPick, onDelete }: { t: Theme; active: boolean; onPick: () => void; onDelete?: () => void }) {
  const colors = [t.red, t.green, t.yellow, t.blue, t.magenta, t.cyan];
  return (
    <div className={`theme-card ${active ? "on" : ""}`} onClick={onPick} role="radio" aria-checked={active} tabIndex={0} onKeyDown={(e) => e.key === "Enter" && onPick()}>
      <div className="theme-preview" style={{ background: t.background, color: t.foreground }}>
        <span>~/dev $ ls</span>
        <span className="theme-dots">
          {colors.map((col, i) => (
            <i key={i} style={{ background: col }} />
          ))}
        </span>
      </div>
      <div className="theme-name">
        {t.name}
        {onDelete && (
          <span
            className="theme-del"
            title="Remove theme"
            onClick={(e) => {
              e.stopPropagation();
              onDelete();
            }}
          >
            ×
          </span>
        )}
      </div>
    </div>
  );
}

/** A miniature of the app window drawn in the theme's own colors. */
function UiThemeCard({ label, theme: t, active, onPick }: { label: string; theme: UiTheme; active: boolean; onPick: () => void }) {
  const line = `color-mix(in srgb, ${t.text} 14%, ${t.surface})`;
  const faint = `color-mix(in srgb, ${t.text} 40%, ${t.surface})`;
  return (
    <div
      className={`ui-theme-card ${active ? "on" : ""}`}
      role="radio"
      aria-checked={active}
      tabIndex={0}
      onClick={onPick}
      onKeyDown={(e) => {
        if (e.key === "Enter" || e.key === " ") {
          e.preventDefault();
          onPick();
        }
      }}
    >
      <div className="mini" style={{ background: t.bg, borderColor: line }} aria-hidden="true">
        <div className="mini-side" style={{ background: t.surface, borderColor: line }}>
          <i style={{ background: t.accent, width: "46%" }} />
          <i className="mini-ws" style={{ background: `color-mix(in srgb, ${t.text} 12%, ${t.surface})` }}>
            <b style={{ background: t.text }} />
          </i>
          <i className="mini-ws">
            <b style={{ background: faint }} />
            <em style={{ background: t.attention }} />
          </i>
          <i className="mini-ws">
            <b style={{ background: faint }} />
          </i>
        </div>
        <div className="mini-main">
          <div className="mini-tabs" style={{ background: t.surface, borderColor: line }}>
            <span style={{ background: t.bg, boxShadow: `inset 0 2px 0 ${t.accent}` }} />
            <span />
          </div>
          <div className="mini-term">
            <i style={{ background: t.text, width: "62%" }} />
            <i style={{ background: faint, width: "40%" }} />
            <i style={{ background: t.ok, width: "28%" }} />
            <i style={{ background: t.accent, width: "8%" }} />
          </div>
        </div>
      </div>
      <div className="ui-theme-name">
        <span>{label}</span>
        <span className="dim">{t.note}</span>
      </div>
    </div>
  );
}

function Appearance({ c, builtin, save }: { c: Config; builtin: Theme[]; save: Save }) {
  const [importing, setImporting] = useState<Theme[] | null>(null);
  const [picked, setPicked] = useState<Set<string>>(new Set());
  const [importErr, setImportErr] = useState<string | null>(null);
  const [paste, setPaste] = useState<string | null>(null);
  const osLight = useStore((s) => s.osLight);
  const [pair, setPair] = useState<"dark" | "light">(() => (c.follow_os_theme && osLight ? "light" : "dark"));
  const custom = c.themes;
  const startImport = (text?: string) => {
    setImportErr(null);
    api
      .configImportWt(text ? { text } : {})
      .then((list) => {
        setImporting(list);
        setPicked(new Set(list.filter((t) => !builtin.some((b) => b.name === t.name)).map((t) => t.name)));
        setPaste(null);
      })
      .catch((e) => {
        setImportErr(String(e));
        if (!text) setPaste((p) => p ?? "");
      });
  };
  const doImport = () => {
    const add = (importing ?? []).filter((t) => picked.has(t.name));
    const next = [...custom.filter((t) => !add.some((a) => a.name === t.name)), ...add];
    void save(["themes"], next);
    setImporting(null);
  };
  const follow = !!c.follow_os_theme;
  // With "follow Windows", the pickers below edit either the dark or the light pair.
  const light = follow && pair === "light";
  const themeKey = light ? "light_theme" : "theme";
  const uiKey = light ? "light_ui_theme" : "ui_theme";
  const curTheme = (light ? c.light_theme : c.theme) || (light ? "Hivetty Light" : "Hivetty Dark");
  const curUi = (light ? c.light_ui_theme : c.ui_theme) || MATCH_TERMINAL;
  const terminal = pickTheme({ theme: curTheme, themes: c.themes }, builtin);
  const uiChoices: { value: string; label: string; theme: UiTheme }[] = [
    ...(terminal ? [{ value: MATCH_TERMINAL, label: "Match terminal", theme: fromTerminal(terminal) }] : []),
    ...UI_THEMES.map((t) => ({ value: t.name, label: t.name, theme: t })),
  ];
  const uiCurrent = UI_THEMES.some((t) => t.name === curUi) ? curUi : MATCH_TERMINAL;
  return (
    <section>
      <h2>Light and dark</h2>
      <Row label="Follow Windows" hint="Switch between a dark and a light theme when Windows changes app mode (Settings → Personalization → Colors).">
        <Toggle
          checked={follow}
          onChange={(v) => {
            void save(["follow_os_theme"], v || undefined);
            setPair(v && osLight ? "light" : "dark");
          }}
        />
      </Row>
      {follow && (
        <div className="seg-row">
          <div className="seg" role="tablist" aria-label="Theme to edit">
            {(["dark", "light"] as const).map((p) => (
              <button key={p} role="tab" aria-selected={pair === p} className={pair === p ? "on" : ""} onClick={() => setPair(p)}>
                {p === "dark" ? "Dark mode theme" : "Light mode theme"}
              </button>
            ))}
          </div>
          <span className="set-hint">Windows is in {osLight ? "light" : "dark"} mode now.</span>
        </div>
      )}
      <h2>Interface</h2>
      <p className="set-hint set-lede">Colors for the sidebar, tabs, panels and dialogs. “Match terminal” takes them from the terminal theme below.</p>
      <div className="ui-theme-grid" role="radiogroup" aria-label="Interface theme">
        {uiChoices.map((o) => (
          <UiThemeCard key={o.value} label={o.label} theme={o.theme} active={uiCurrent === o.value} onPick={() => save([uiKey], o.value)} />
        ))}
      </div>
      <h2>Terminal colors</h2>
      <div className="theme-grid" role="radiogroup" aria-label="Terminal theme">
        {builtin.map((t) => (
          <Swatch key={t.name} t={t} active={curTheme === t.name} onPick={() => save([themeKey], t.name)} />
        ))}
        {custom.map((t, i) => (
          <Swatch
            key={`c-${t.name}-${i}`}
            t={t}
            active={curTheme === t.name}
            onPick={() => save([themeKey], t.name)}
            onDelete={() => save(["themes"], custom.filter((_, j) => j !== i))}
          />
        ))}
      </div>
      <div className="set-actions">
        <button onClick={() => startImport()}>Import from Windows Terminal…</button>
        {paste === null && <button onClick={() => setPaste("")}>Paste a scheme…</button>}
      </div>
      {importErr && <div className="set-hint err">{importErr}</div>}
      {paste !== null && (
        <div className="import-box">
          <div className="set-hint">Paste a Windows Terminal color scheme (one object, a list, or a whole settings.json).</div>
          <textarea className="set-paste" value={paste} spellCheck={false} onChange={(e) => setPaste(e.target.value)} placeholder={'{ "name": "My Theme", "background": "#1e1e2e", "foreground": "#cdd6f4", "black": "#45475a", ... }'} />
          <div className="set-actions">
            <button onClick={() => startImport(paste)} disabled={!paste.trim()}>
              Read scheme
            </button>
            <button onClick={() => setPaste(null)}>Cancel</button>
          </div>
        </div>
      )}
      {importing && (
        <div className="import-box">
          <div className="set-hint">Pick the color schemes to add.</div>
          <div className="import-list">
            {importing.map((t) => (
              <label key={t.name} className="fif-check">
                <input
                  type="checkbox"
                  checked={picked.has(t.name)}
                  onChange={() =>
                    setPicked((p) => {
                      const n = new Set(p);
                      if (n.has(t.name)) n.delete(t.name);
                      else n.add(t.name);
                      return n;
                    })
                  }
                />
                <span className="mini-swatch" style={{ background: t.background, borderColor: t.foreground }} />
                {t.name}
              </label>
            ))}
          </div>
          <div className="set-actions">
            <button onClick={doImport} disabled={picked.size === 0}>
              Add {picked.size} {picked.size === 1 ? "theme" : "themes"}
            </button>
            <button onClick={() => setImporting(null)}>Cancel</button>
          </div>
        </div>
      )}
      <h2>Font</h2>
      <Row label="Font family" hint="CSS font list; the first installed font wins.">
        <Field wide value={c.font.family} onCommit={(v) => save(["font", "family"], v || undefined)} />
      </Row>
      <Row label="Size">
        <Field type="number" min={6} max={48} step={1} value={c.font.size} onCommit={(v) => save(["font", "size"], num(v))} />
      </Row>
      <Row label="Line height">
        <Field type="number" min={0.8} max={3} step={0.05} value={c.font.line_height} onCommit={(v) => save(["font", "line_height"], num(v))} />
      </Row>
      <h2>Cursor</h2>
      <Row label="Style">
        <select value={c.cursor.style} onChange={(e) => save(["cursor", "style"], e.target.value)}>
          <option value="bar">Bar</option>
          <option value="block">Block</option>
          <option value="underline">Underline</option>
        </select>
      </Row>
      <Row label="Blink">
        <Toggle checked={c.cursor.blink} onChange={(v) => save(["cursor", "blink"], v)} />
      </Row>
    </section>
  );
}

/** Records a key chord when focused (Esc cancels, Backspace clears). */
function HotkeyField({ value, onCommit }: { value: string; onCommit: (v: string) => void }) {
  const [rec, setRec] = useState(false);
  return (
    <span className="hotkey-field">
      <button
        className={rec ? "on" : ""}
        onClick={() => {
          setRec(true);
          setSuspended(true);
        }}
        onBlur={() => {
          setRec(false);
          setSuspended(false);
        }}
        onKeyDown={(e) => {
          if (!rec) return;
          e.preventDefault();
          e.stopPropagation();
          if (e.key === "Escape") {
            setRec(false);
            setSuspended(false);
            return;
          }
          if (e.key === "Backspace" || e.key === "Delete") {
            onCommit("");
            setRec(false);
            setSuspended(false);
            return;
          }
          const chord = chordOf(e.nativeEvent);
          if (!chord) return; // a modifier alone
          const withWin = chord.replace(/\bmeta\b/, "win");
          onCommit(withWin);
          setRec(false);
          setSuspended(false);
        }}
      >
        {rec ? "Press keys…" : value ? prettyChord(value.toLowerCase()) : "Set hotkey"}
      </button>
      {value && !rec && <button onClick={() => onCommit("")}>Clear</button>}
    </span>
  );
}

function TerminalSection({ c, save }: { c: Config; save: Save }) {
  const t = c.terminal;
  const info = useStore((s) => s.info);
  return (
    <section>
      <h2>Terminal</h2>
      <Row label="Scrollback lines" hint="Per terminal. Larger values use more memory.">
        <Field type="number" min={0} max={200000} step={1000} value={t.scrollback} onCommit={(v) => save(["terminal", "scrollback"], num(v))} />
      </Row>
      <Row label="Copy on select" hint="Copy text to the clipboard as soon as you select it.">
        <Toggle checked={t.copy_on_select} onChange={(v) => save(["terminal", "copy_on_select"], v)} />
      </Row>
      <Row label="Confirm multi-line paste" hint="Ask before pasting several lines into a shell without bracketed paste.">
        <Toggle checked={t.confirm_multiline_paste} onChange={(v) => save(["terminal", "confirm_multiline_paste"], v)} />
      </Row>
      <Row label="tmux compatibility" hint="Put a tmux-compatible command on PATH in local terminals so tools that drive tmux (e.g. Claude Code agent teams) open Hivetty splits. Applies to new terminals.">
        <Toggle checked={t.tmux_shim} onChange={(v) => save(["terminal", "tmux_shim"], v)} />
      </Row>
      <Row label="Agent notifications" hint="When Hivetty starts, install its hooks into the coding agents you have (Claude Code, Codex, Gemini CLI, Copilot CLI, Cursor CLI, OpenCode), so an agent that finishes or needs input marks its pane, tab and workspace. Agents already running pick this up after a restart.">
        <Toggle checked={t.agent_hooks} onChange={(v) => save(["terminal", "agent_hooks"], v)} />
      </Row>
      <Row label="WSL shell integration" hint="In WSL terminals whose login shell is bash, report the folder and prompt marks so splits, git info and Find in Files follow you.">
        <Toggle checked={t.wsl_shell_integration} onChange={(v) => save(["terminal", "wsl_shell_integration"], v)} />
      </Row>
      <Row label="Screen reader support" hint="Expose terminal output to Narrator, NVDA or JAWS. Makes heavy output a little slower.">
        <Toggle checked={t.screen_reader} onChange={(v) => save(["terminal", "screen_reader"], v)} />
      </Row>
      <Row label="Inline images" hint="Show images programs print with Sixel or the iTerm2 protocol (chafa -f sixel, wezterm imgcat, viu, timg).">
        <Toggle checked={t.inline_images ?? true} onChange={(v) => save(["terminal", "inline_images"], v)} />
      </Row>
      <Row
        label="Fast ConPTY"
        hint={`Use the ConPTY that ships with Hivetty (from Windows Terminal) instead of Windows' own: several times faster when agents print a lot, and it passes Sixel images through. Applies after restarting Hivetty. Now using: ${info?.conpty === "bundled" ? "Hivetty's" : "Windows'"}.`}
      >
        <Toggle checked={t.bundled_conpty ?? true} onChange={(v) => save(["terminal", "bundled_conpty"], v)} />
      </Row>
      <h2>Window</h2>
      <Row label="Global hotkey" hint="Press it in any app to bring Hivetty to the front; press it again to hide it (quake style). E.g. Ctrl+` or Win+Alt+H. Empty: off.">
        <HotkeyField value={c.window?.global_hotkey ?? ""} onCommit={(v) => save(["window", "global_hotkey"], v || undefined)} />
      </Row>
      {c.window?.global_hotkey && (
        <Row label="Minimize instead of hide" hint="When the hotkey puts Hivetty away, keep it on the taskbar.">
          <Toggle checked={c.window.hotkey_minimizes} onChange={(v) => save(["window", "hotkey_minimizes"], v)} />
        </Row>
      )}
      <h2>Opening files</h2>
      <Row label="Editor command" hint="Used by Find in Files. {file}, {line} and {col} are filled in. Leave empty for VS Code (if installed) or the default app.">
        <Field wide placeholder="nvim +{line} {file}" value={c.editor?.command ?? ""} onCommit={(v) => save(["editor"], v.trim() ? { command: v.trim(), terminal: c.editor?.terminal ?? true } : undefined)} />
      </Row>
      {c.editor && (
        <Row label="Run editor in a split" hint="On for terminal editors (vim, helix, micro); off for GUI editors.">
          <Toggle checked={c.editor.terminal} onChange={(v) => save(["editor", "terminal"], v)} />
        </Row>
      )}
    </section>
  );
}

const DEFAULT_NOTIFICATIONS: NotificationsConfig = {
  chime: { agent_finished: true, agent_waiting: true, other: true },
  toast: { agent_finished: true, agent_waiting: true, other: true },
  quiet_hours: { enabled: false, start: "22:00", end: "08:00" },
};

const EVENTS: [keyof NotifyEvents, string, string][] = [
  ["agent_waiting", "Agent needs you", "A permission prompt or a question"],
  ["agent_finished", "Agent finished", "The end of an agent's turn"],
  ["other", "Other notifications", "Programs (OSC 9/777, hivetty notify) and other agent messages"],
];

function TimeField({ value, onCommit }: { value: string; onCommit: (v: string) => void }) {
  return <input type="time" className="set-time" value={parseHhmm(value) === null ? "" : value.padStart(5, "0")} onChange={(e) => e.target.value && onCommit(e.target.value)} />;
}

function NotificationsSection({ c, save }: { c: Config; save: Save }) {
  const t = c.terminal;
  const n: NotificationsConfig = {
    chime: { ...DEFAULT_NOTIFICATIONS.chime, ...c.notifications?.chime },
    toast: { ...DEFAULT_NOTIFICATIONS.toast, ...c.notifications?.toast },
    quiet_hours: { ...DEFAULT_NOTIFICATIONS.quiet_hours, ...c.notifications?.quiet_hours },
  };
  const workspaces = useStore((s) => s.model.workspaces);
  const q = n.quiet_hours;
  return (
    <section>
      <h2>Notifications</h2>
      <p className="set-hint set-lede">
        Panes, tabs and workspaces that need you are always marked in Hivetty. These settings decide which of those also chime or pop up a Windows notification (shown only
        while Hivetty isn't in front).
      </p>
      <Row label="Attention sound" hint="Hivetty's chime. Turn it off to silence every event below.">
        <Toggle checked={t.attention_sound} onChange={(v) => save(["terminal", "attention_sound"], v)} />
        <button onClick={() => void api.playAttentionSound()}>Preview</button>
      </Row>
      <div className="notif-grid" role="table" aria-label="Events">
        <div role="row" className="notif-grid-head">
          <span role="columnheader">Event</span>
          <span role="columnheader">Chime</span>
          <span role="columnheader">Windows notification</span>
        </div>
        {EVENTS.map(([key, label, hint]) => (
          <div role="row" key={key}>
            <span role="cell">
              {label}
              <span className="set-hint">{hint}</span>
            </span>
            <span role="cell">
              <input type="checkbox" aria-label={`Chime: ${label}`} disabled={!t.attention_sound} checked={n.chime[key]} onChange={(e) => save(["notifications", "chime", key], e.target.checked)} />
            </span>
            <span role="cell">
              <input type="checkbox" aria-label={`Windows notification: ${label}`} checked={n.toast[key]} onChange={(e) => save(["notifications", "toast", key], e.target.checked)} />
            </span>
          </div>
        ))}
      </div>
      <Row label="Bell" hint="What a bell (BEL) does in a pane you're not looking at.">
        <select value={t.bell} onChange={(e) => save(["terminal", "bell"], e.target.value)}>
          <option value="attention">Mark the pane</option>
          <option value="sound">Mark the pane and beep</option>
          <option value="none">Ignore</option>
        </select>
      </Row>
      <h2>Quiet hours</h2>
      <Row label="Quiet hours" hint="No chimes, beeps or Windows notifications during this time each day. Notifications still collect in Hivetty.">
        <Toggle checked={q.enabled} onChange={(v) => save(["notifications", "quiet_hours", "enabled"], v)} />
      </Row>
      {q.enabled && (
        <Row label="From – to" hint="Local time. An end before the start runs overnight.">
          <span className="set-inline">
            <TimeField value={q.start} onCommit={(v) => save(["notifications", "quiet_hours", "start"], v)} />
            <span className="dim">to</span>
            <TimeField value={q.end} onCommit={(v) => save(["notifications", "quiet_hours", "end"], v)} />
          </span>
        </Row>
      )}
      <h2>Muted workspaces</h2>
      <p className="set-hint set-lede">A muted workspace never chimes or pops up notifications, but still shows what needs you. Mute one from its right-click menu in the sidebar.</p>
      {workspaces.length === 0 && <div className="set-hint">No workspaces open.</div>}
      {workspaces.map((w) => (
        <Row key={w.id} label={w.name}>
          <label className="set-inline">
            <input type="checkbox" checked={!!w.muted} onChange={(e) => void api.updateWorkspace(w.id, { muted: e.target.checked })} /> Muted
          </label>
        </Row>
      ))}
    </section>
  );
}

function Shells({ c, save }: { c: Config; save: Save }) {
  const info = useStore((s) => s.info);
  const profiles = info?.profiles ?? [];
  const [draft, setDraft] = useState({ name: "", command: "", args: "" });
  const add = () => {
    if (!draft.name.trim() || !draft.command.trim()) return;
    let id = draft.name.toLowerCase().replace(/[^a-z0-9]+/g, "-").replace(/^-|-$/g, "") || "custom";
    while (profiles.some((p) => p.id === id) || c.profiles.some((p) => p.id === id)) id += "-2";
    const args = draft.args.match(/"[^"]*"|\S+/g)?.map((a) => a.replace(/^"|"$/g, "")) ?? [];
    void save(["profiles"], [...c.profiles, { id, name: draft.name.trim(), command: draft.command.trim(), args }]);
    setDraft({ name: "", command: "", args: "" });
  };
  return (
    <section>
      <h2>Shells</h2>
      <Row label="Default shell" hint="Used for new workspaces, tabs and splits.">
        <select value={info?.default_profile ?? ""} onChange={(e) => save(["default_profile"], e.target.value)}>
          {profiles.map((p) => (
            <option key={p.id} value={p.id}>
              {p.name}
            </option>
          ))}
        </select>
      </Row>
      <div className="set-list">
        {profiles.map((p) => {
          const isCustom = c.profiles.some((cp) => cp.id === p.id);
          return (
            <div key={p.id} className="set-item">
              <div>
                <div>
                  {p.name} <code className="dim">{p.id}</code>
                </div>
                <div className="set-hint mono">
                  {p.command} {p.args.join(" ")}
                </div>
              </div>
              {isCustom ? (
                <button onClick={() => save(["profiles"], c.profiles.filter((cp) => cp.id !== p.id))}>Remove</button>
              ) : (
                <button onClick={() => save(["hidden_profiles"], [...c.hidden_profiles, p.id])} disabled={profiles.length <= 1}>
                  Hide
                </button>
              )}
            </div>
          );
        })}
        {c.hidden_profiles.map((id) => (
          <div key={id} className="set-item hidden">
            <div>
              <code>{id}</code> <span className="set-hint">hidden</span>
            </div>
            <button onClick={() => save(["hidden_profiles"], c.hidden_profiles.filter((h) => h !== id))}>Show</button>
          </div>
        ))}
      </div>
      <h2>Add a shell</h2>
      <div className="set-form">
        <input placeholder="Name (e.g. Nushell)" value={draft.name} onChange={(e) => setDraft({ ...draft, name: e.target.value })} />
        <input placeholder="Program (e.g. nu.exe)" value={draft.command} onChange={(e) => setDraft({ ...draft, command: e.target.value })} spellCheck={false} />
        <input placeholder="Arguments" value={draft.args} onChange={(e) => setDraft({ ...draft, args: e.target.value })} spellCheck={false} onKeyDown={(e) => e.key === "Enter" && add()} />
        <button onClick={add} disabled={!draft.name.trim() || !draft.command.trim()}>
          Add
        </button>
      </div>
      <div className="set-hint">For a starting folder or environment variables, edit the profile in hivetty.json.</div>
    </section>
  );
}

function HostRow() {
  const [h, setH] = useState<HostStatus | null>(null);
  const refresh = () => void api.hostStatus().then(setH).catch(() => setH(null));
  useEffect(refresh, []);
  if (!h) return null;
  return (
    <Row label="Session host" hint={h.exe ? undefined : "hivetty-host.exe wasn't found next to Hivetty, so shells run inside the app."}>
      <span className="set-hint">{h.running ? `Running · ${h.live} of ${h.sessions} shells alive` : "Not running"}</span>
      {h.running && (
        <button
          onClick={() => {
            if (window.confirm("Stop the session host? Every shell it holds ends.")) void api.hostStop().then(refresh);
          }}
        >
          Stop
        </button>
      )}
    </Row>
  );
}

const TOOL_LABEL: Record<AccountTool, string> = { claude: "Claude Code", codex: "Codex" };

function AccountsSection({ c, save }: { c: Config; save: Save }) {
  const [status, setStatus] = useState<AccountStatus[] | null>(null);
  const [err, setErr] = useState<string | null>(null);
  const [adding, setAdding] = useState<AccountTool | null>(null);
  const refresh = () => api.accountsStatus().then(setStatus).catch((e) => setErr(String(e)));
  // re-read after config changes, and every few seconds so a finished sign-in shows up
  useEffect(() => {
    void refresh();
    const t = setInterval(refresh, 4000);
    return () => clearInterval(t);
  }, [c.accounts]);
  const run = (p: Promise<unknown>) => p.then(() => { setErr(null); return refresh(); }).catch((e) => setErr(String(e)));

  return (
    <section>
      <h2>Accounts</h2>
      <div className="set-hint set-lede">
        Keep several Claude Code and Codex logins and pick one per workspace (right-click a workspace in the sidebar). Each account is its own config
        folder, passed to new terminals as <span className="mono">CLAUDE_CONFIG_DIR</span> / <span className="mono">CODEX_HOME</span>, so workspaces on different accounts run side by side. Open terminals pick up a change at their next command; an agent already running keeps its account until it restarts (or routing moves it, below).
      </div>
      {err && <div className="set-problems"><div className="err">{err}</div></div>}
      {(["claude", "codex"] as AccountTool[]).map((tool) => {
        const rows = status?.filter((s) => s.tool === tool) ?? [];
        return (
          <div key={tool} className="acct-tool">
            <h3>{TOOL_LABEL[tool]}</h3>
            <div className="set-list">
              {rows.map((a) => (
                <div key={a.id} className={`set-item acct ${a.is_default ? "is-default" : ""}`}>
                  <div className="acct-main">
                    <div className="acct-name">
                      {a.name}
                      {a.is_default && <span className="acct-badge">Default</span>}
                    </div>
                    <div className="set-hint">
                      <span className={`acct-dot ${a.signed_in ? "ok" : ""}`} />
                      {a.signed_in ? `Signed in${a.who ? ` as ${a.who}` : ""}` : "Not signed in"}
                      <span className="mono acct-dir" title={a.dir}> · {a.dir}</span>
                    </div>
                  </div>
                  <div className="set-control">
                    <button onClick={() => run(api.accountSignIn(tool, a.id))} title="Opens a workspace running the sign-in with this account">
                      {a.signed_in ? "Switch login" : "Sign in"}
                    </button>
                    {!a.is_default && <button onClick={() => run(api.accountSetDefault(tool, a.id))}>Make default</button>}
                    {a.id !== "default" && (
                      <button
                        className="danger"
                        onClick={() => {
                          if (!window.confirm(`Remove the ${TOOL_LABEL[tool]} account "${a.name}" from Hivetty?`)) return;
                          const del = a.managed && window.confirm(`Also delete its folder (login, history, settings)?\n${a.dir}\n\nCancel keeps the folder.`);
                          void run(api.accountRemove(tool, a.id, del));
                        }}
                      >
                        Remove
                      </button>
                    )}
                  </div>
                </div>
              ))}
            </div>
            {adding === tool ? (
              <AddAccount tool={tool} onDone={() => setAdding(null)} onAdded={(id) => { setAdding(null); void run(api.accountSignIn(tool, id)); }} />
            ) : (
              <button onClick={() => setAdding(tool)}>Add {TOOL_LABEL[tool]} account…</button>
            )}
          </div>
        );
      })}
      <RoutingSettings c={c} save={save} />
    </section>
  );
}

const ROUTING_DEFAULTS = { enabled: true, move_sessions: true, move_back: true, resume_prompt: "continue" };

function RoutingSettings({ c, save }: { c: Config; save: Save }) {
  const r = { ...ROUTING_DEFAULTS, ...(c.accounts.routing ?? {}) };
  const set = (k: keyof typeof ROUTING_DEFAULTS, v: unknown) => save(["accounts", "routing", k], v);
  return (
    <div className="acct-tool">
      <h3>When an account hits its limit</h3>
      <Row
        label="Switch to another account"
        hint="When a Claude Code or Codex account runs out of its plan limit, new sessions use the next signed-in account (the default first, then the others in order) until the limit resets. Then everything goes back."
      >
        <Toggle checked={r.enabled} onChange={(v) => set("enabled", v)} />
      </Row>
      {r.enabled && (
        <>
          <Row label="Move the session that hit the limit" hint="Copy its conversation to the other account, exit the agent and resume it there in the same terminal.">
            <Toggle checked={r.move_sessions} onChange={(v) => set("move_sessions", v)} />
          </Row>
          {r.move_sessions && (
            <Row label="Prompt after moving" hint="Sent to the resumed session so it carries on with the interrupted turn. Leave empty to resume and wait for you.">
              <Field value={r.resume_prompt} placeholder="(none)" onCommit={(v) => set("resume_prompt", v.trim())} />
            </Row>
          )}
          <Row label="Move sessions back after the reset" hint="Once the limit resets, moved sessions go back to their account the next time they sit idle for two minutes (never while one is working or in view).">
            <Toggle checked={r.move_back} onChange={(v) => set("move_back", v)} />
          </Row>
        </>
      )}
    </div>
  );
}

function AddAccount({ tool, onDone, onAdded }: { tool: AccountTool; onDone: () => void; onAdded: (id: string) => void }) {
  const [name, setName] = useState("");
  const [copy, setCopy] = useState(true);
  const [dir, setDir] = useState<string | null>(null);
  const [err, setErr] = useState<string | null>(null);
  const [busy, setBusy] = useState(false);
  const add = () => {
    setBusy(true);
    api
      .accountAdd(tool, name, copy, dir ?? undefined)
      .then((a) => onAdded(a.id))
      .catch((e) => setErr(String(e)))
      .finally(() => setBusy(false));
  };
  return (
    <div className="acct-add">
      <div className="set-form">
        <input autoFocus placeholder="Name, e.g. Work" value={name} onChange={(e) => setName(e.target.value)} onKeyDown={(e) => e.key === "Enter" && name.trim() && add()} />
        <button disabled={!name.trim() || busy} onClick={add}>Add and sign in</button>
        <button onClick={onDone}>Cancel</button>
      </div>
      {!dir && (
        <label className="fif-check">
          <input type="checkbox" checked={copy} onChange={() => setCopy((v) => !v)} /> Copy my settings{tool === "claude" ? " (settings.json, CLAUDE.md, agents, commands, skills)" : " (config.toml, AGENTS.md, prompts, skills)"}
        </label>
      )}
      <div className="set-hint">
        {dir ? (
          <>Uses existing folder <span className="mono">{dir}</span> <button className="linkish" onClick={() => setDir(null)}>use a new one</button></>
        ) : (
          <>A new folder is made under Hivetty's data folder. <button className="linkish" onClick={() => api.pickFolder("Existing config folder").then((d) => d && setDir(d))}>Use an existing config folder instead…</button></>
        )}
      </div>
      {err && <div className="err">{err}</div>}
    </div>
  );
}

function SessionSection({ c, save }: { c: Config; save: Save }) {
  const s = c.session;
  const [saved, setSaved] = useState<string | null>(null);
  return (
    <section>
      <h2>Session</h2>
      <Row label="Restore on launch" hint="Reopen workspaces, tabs, splits, folders and browser pages.">
        <Toggle checked={s.restore} onChange={(v) => save(["session", "restore"], v)} />
      </Row>
      <Row label="Restore scrollback" hint="Save terminal output with the session. Secret-looking values (tokens, passwords, keys) are redacted before saving.">
        <Toggle checked={s.scrollback} onChange={(v) => save(["session", "scrollback"], v)} />
      </Row>
      {s.scrollback && (
        <Row label="Lines saved per terminal">
          <Field type="number" min={0} max={100000} step={500} value={s.scrollback_lines} onCommit={(v) => save(["session", "scrollback_lines"], num(v))} />
        </Row>
      )}
      <Row label="Resume agent sessions automatically" hint="Run e.g. claude --resume <id> in panes that had an agent session. Off: restored panes show a Resume button.">
        <Toggle checked={s.resume_agents} onChange={(v) => save(["session", "resume_agents"], v)} />
      </Row>
      <Row label="Keep shells running after closing" hint="New terminals run in a background session host (hivetty-host.exe), so shells and agents keep working when Hivetty closes and are reattached on the next launch.">
        <Toggle checked={s.persistent} onChange={(v) => save(["session", "persistent"], v)} />
      </Row>
      <HostRow />
      <div className="set-actions">
        <button onClick={() => api.sessionSave().then((p) => setSaved(p)).catch((e) => setSaved(String(e)))}>Save session now</button>
        {saved && <span className="set-hint mono">{saved}</span>}
      </div>
      <div className="set-hint">Commands that started a pane are not saved or re-run.</div>
    </section>
  );
}

function UpdatesSection({ c, save }: { c: Config; save: Save }) {
  const u = c.updates;
  const st = useStore((s) => s.update);
  const progress = useStore((s) => s.updateProgress);
  const [err, setErr] = useState<string | null>(null);
  useEffect(() => {
    api.updateStatus().then((s) => useStore.getState().set({ update: s }));
  }, [u.channel, u.endpoint]);
  const busy = st?.state === "checking" || st?.state === "downloading" || st?.state === "installing" || progress !== null;
  let line = "";
  switch (st?.state) {
    case "unconfigured":
      line = "This build has no update server. Set an update URL below to enable updates.";
      break;
    case "checking":
      line = "Checking…";
      break;
    case "none":
      line = `You're up to date (${st.channel}).`;
      break;
    case "available":
      line = `Hivetty ${st.version} is available.`;
      break;
    case "downloading":
      line = progress !== null ? `Downloading… ${Math.round(progress * 100)}%` : "Downloading…";
      break;
    case "installing":
      line = "Installing; Hivetty will restart.";
      break;
    case "error":
      line = `Couldn't check for updates: ${st.error}`;
      break;
  }
  const persistent = c.session.persistent;
  return (
    <section>
      <h2>Updates</h2>
      <Row label="Version">
        <span className="mono">{st?.current ?? useStore.getState().info?.version ?? ""}</span>
      </Row>
      <Row label="Channel" hint="Stable gets tested releases. Nightly gets a build of the latest code every day.">
        <select value={u.channel} onChange={(e) => save(["updates", "channel"], e.target.value)}>
          <option value="stable">Stable</option>
          <option value="nightly">Nightly</option>
        </select>
      </Row>
      <Row label="Check automatically" hint="Look for updates at startup and every few hours. Nothing installs without asking.">
        <Toggle checked={u.check} onChange={(v) => save(["updates", "check"], v)} />
      </Row>
      <Row label="Update URL" hint="Advanced: an update manifest URL to use instead of the built-in one. {{channel}} becomes stable or nightly.">
        <Field wide placeholder="built-in" value={u.endpoint ?? ""} onCommit={(v) => save(["updates", "endpoint"], v.trim() || undefined)} />
      </Row>
      <div className="set-actions">
        <button
          disabled={busy || st?.state === "unconfigured"}
          onClick={() => {
            setErr(null);
            checkForUpdates().catch((e) => setErr(String(e)));
          }}
        >
          Check now
        </button>
        {st?.state === "available" && (
          <button className="primary" disabled={busy} onClick={() => installUpdate().catch((e) => setErr(String(e)))}>
            Install {st.version} and restart
          </button>
        )}
        <span className="set-hint" role="status" aria-live="polite">
          {line}
        </span>
      </div>
      {st?.state === "available" && st.notes && <pre className="update-notes">{st.notes}</pre>}
      {st?.state === "available" && !persistent && (
        <div className="set-hint">Installing closes Hivetty; your layout is restored, but running shells end. Turn on "Keep shells running after closing" (Session) to keep them.</div>
      )}
      {err && <div className="set-problems"><div className="err">{err}</div></div>}
      <Diagnostics />
    </section>
  );
}

function Diagnostics() {
  const [msg, setMsg] = useState("");
  const run = (p: Promise<unknown>, ok: string) => p.then(() => setMsg(ok)).catch((e) => setMsg(String(e)));
  return (
    <>
      <h3>Report a problem</h3>
      <div className="set-hint">Copies versions, settings that matter for bugs, the latest crash and the end of the log. Terminal contents aren't included, and secret-looking values are masked. Read it before you share it.</div>
      <div className="set-actions">
        <button onClick={() => run(api.diagnosticsCopy(), "Copied")}>Copy diagnostics</button>
        <button onClick={() => run(api.logsOpen(), "")}>Open log folder</button>
        <span className="set-hint" role="status" aria-live="polite">{msg}</span>
      </div>
    </>
  );
}

function Keyboard({ c, save }: { c: Config; save: Save }) {
  const [q, setQ] = useState("");
  const [recording, setRecording] = useState<string | null>(null);
  const commands = useStore((s) => s.commands);
  // eslint-disable-next-line react-hooks/exhaustive-deps
  const actions = useMemo(() => buildActions().filter((a) => !a.id.startsWith("profile.")), [commands]);
  // eslint-disable-next-line react-hooks/exhaustive-deps
  const bindings = useMemo(() => currentBindings(), [c.keybindings, c.commands]);
  const byAction = useMemo(() => {
    const m = new Map<string, string[]>();
    for (const [chord, a] of Object.entries(bindings)) m.set(a, [...(m.get(a) ?? []), chord]);
    return m;
  }, [bindings]);

  useEffect(() => {
    if (!recording) return;
    setSuspended(true);
    const onKey = (ev: KeyboardEvent) => {
      ev.preventDefault();
      ev.stopPropagation();
      if (ev.key === "Escape") {
        setRecording(null);
        return;
      }
      const chord = chordOf(ev);
      if (!chord) return; // modifier only
      setRecording(null);
      void save(["keybindings", chord], recording);
    };
    window.addEventListener("keydown", onKey, true);
    return () => {
      window.removeEventListener("keydown", onKey, true);
      setSuspended(false);
    };
  }, [recording, save]);

  const unbind = (chord: string) => {
    const user = Object.keys(c.keybindings).find((k) => normalizeChord(k) === chord);
    // a chord only the user added: delete the entry; a default chord: store null to unbind it
    if (user && !(chord in defaultBindings)) void save(["keybindings", user], undefined);
    else void save(["keybindings", user ?? chord], null);
  };

  const shown = actions.filter((a) => !q || a.title.toLowerCase().includes(q.toLowerCase()) || a.id.includes(q.toLowerCase()) || (byAction.get(a.id) ?? []).some((ch) => prettyChord(ch).toLowerCase().includes(q.toLowerCase())));
  return (
    <section>
      <h2>Keyboard shortcuts</h2>
      <div className="set-actions">
        <input className="wide" placeholder="Search actions or keys" value={q} onChange={(e) => setQ(e.target.value)} />
        {Object.keys(c.keybindings).length > 0 && <button onClick={() => save(["keybindings"], undefined)}>Reset all</button>}
      </div>
      <div className="keys">
        {shown.map((a) => (
          <div key={a.id} className="key-row">
            <span className="key-title">{a.title}</span>
            <span className="key-chords">
              {(byAction.get(a.id) ?? []).map((ch) => (
                <span key={ch} className="kbd">
                  {prettyChord(ch)}
                  <span className="kbd-x" title="Remove" onClick={() => unbind(ch)}>
                    ×
                  </span>
                </span>
              ))}
              <button className={`kbd-add ${recording === a.id ? "rec" : ""}`} onClick={() => setRecording(recording === a.id ? null : a.id)}>
                {recording === a.id ? "Press keys… (Esc cancels)" : "+"}
              </button>
            </span>
          </div>
        ))}
      </div>
    </section>
  );
}

/** file:// URL of the project schema next to the user config. */
function schemaUrl(configPath: string) {
  return "file:///" + configPath.replace(/\\/g, "/").replace(/hivetty\.json$/, "hivetty-project.schema.json");
}

const TARGETS: [CommandTarget, string][] = [
  ["split-right", "Split right"],
  ["split-down", "Split down"],
  ["tab", "New tab"],
  ["workspace", "New workspace"],
  ["current", "Focused terminal"],
];

function Commands({ c, save }: { c: Config; save: Save }) {
  const allCommands = useStore((s) => s.commands);
  const project = useMemo(() => allCommands.filter((x) => x.source), [allCommands]);
  const empty = { name: "", command: "", target: "split-right" as CommandTarget, cwd: "", keybinding: "" };
  const [draft, setDraft] = useState(empty);
  const add = () => {
    if (!draft.name.trim() || !draft.command.trim()) return;
    const cmd: CustomCommand = { name: draft.name.trim(), command: draft.command.trim(), target: draft.target };
    if (draft.cwd.trim()) cmd.cwd = draft.cwd.trim();
    if (draft.keybinding.trim()) cmd.keybinding = normalizeChord(draft.keybinding);
    void save(["commands"], [...c.commands, cmd]);
    setDraft(empty);
  };
  const sources = [...new Set(project.map((p) => p.source!))];
  return (
    <section>
      <h2>Your commands</h2>
      <div className="set-hint">Shown in the command palette (Ctrl+Shift+P) everywhere.</div>
      <div className="set-list">
        {c.commands.length === 0 && <div className="set-hint">None yet.</div>}
        {c.commands.map((cmd, i) => (
          <div key={`${cmd.name}-${i}`} className="set-item">
            <div>
              <div>
                {cmd.name} <span className="set-hint">· {TARGETS.find((t) => t[0] === cmd.target)?.[1]}</span>
                {cmd.keybinding && <span className="kbd small">{prettyChord(normalizeChord(cmd.keybinding))}</span>}
              </div>
              <div className="set-hint mono">{cmd.command}</div>
            </div>
            <button onClick={() => save(["commands"], c.commands.filter((_, j) => j !== i))}>Remove</button>
          </div>
        ))}
      </div>
      <div className="set-form">
        <input placeholder="Name" value={draft.name} onChange={(e) => setDraft({ ...draft, name: e.target.value })} />
        <input className="grow" placeholder="Command (e.g. pnpm dev)" value={draft.command} spellCheck={false} onChange={(e) => setDraft({ ...draft, command: e.target.value })} />
        <select value={draft.target} onChange={(e) => setDraft({ ...draft, target: e.target.value as CommandTarget })}>
          {TARGETS.map(([v, l]) => (
            <option key={v} value={v}>
              {l}
            </option>
          ))}
        </select>
      </div>
      <div className="set-form">
        <input className="grow" placeholder="Folder (optional)" value={draft.cwd} spellCheck={false} onChange={(e) => setDraft({ ...draft, cwd: e.target.value })} />
        <input placeholder="Shortcut, e.g. Ctrl+Alt+D" value={draft.keybinding} onChange={(e) => setDraft({ ...draft, keybinding: e.target.value })} onKeyDown={(e) => e.key === "Enter" && add()} />
        <button onClick={add} disabled={!draft.name.trim() || !draft.command.trim()}>
          Add
        </button>
      </div>
      <h2>Project commands</h2>
      <div className="set-hint">
        Add a <code>hivetty.json</code> (or <code>.hivetty.json</code>) to a repository. Hivetty reads it from the focused pane's folder and every folder above it:
      </div>
      <pre className="set-code">{`{
  "$schema": "${schemaUrl(useStore.getState().config?.path ?? "")}",
  "commands": [
    { "name": "Dev server", "command": "pnpm dev", "target": "split-right" },
    { "name": "Tests", "command": "cargo test", "target": "split-down", "cwd": "crates" }
  ]
}`}</pre>
      {sources.length === 0 ? (
        <div className="set-hint">No project commands for the focused pane.</div>
      ) : (
        sources.map((src) => (
          <div key={src} className="set-list">
            <div className="set-hint mono">{src}</div>
            {project
              .filter((p) => p.source === src)
              .map((p) => (
                <div key={p.name} className="set-item">
                  <div>
                    <div>{p.name}</div>
                    <div className="set-hint mono">{p.command}</div>
                  </div>
                </div>
              ))}
          </div>
        ))
      )}
    </section>
  );
}

function PromptsSection({ c, save }: { c: Config; save: Save }) {
  const allPrompts = useStore((s) => s.prompts);
  const project = useMemo(() => allPrompts.filter((p) => p.source), [allPrompts]);
  const empty = { name: "", text: "", submit: false, keybinding: "" };
  const [draft, setDraft] = useState(empty);
  const [editing, setEditing] = useState<number | null>(null);
  const prompts = c.prompts ?? [];
  const add = () => {
    if (!draft.name.trim() || !draft.text) return;
    const p: Prompt = { name: draft.name.trim(), text: draft.text };
    if (draft.submit) p.submit = true;
    if (draft.keybinding.trim()) p.keybinding = normalizeChord(draft.keybinding);
    const next = editing !== null ? prompts.map((x, i) => (i === editing ? p : x)) : [...prompts, p];
    void save(["prompts"], next);
    setDraft(empty);
    setEditing(null);
  };
  const sources = [...new Set(project.map((p) => p.source!))];
  return (
    <section>
      <h2>Your prompts</h2>
      <div className="set-hint">
        Saved prompts and task templates for agents (or any terminal). Insert one with Ctrl+Alt+P or from the command palette. Placeholders:{" "}
        <code>{"{selection}"}</code> selected terminal text, <code>{"{clipboard}"}</code>, <code>{"{cwd}"}</code>, <code>{"{branch}"}</code>, <code>{"{date}"}</code>, and{" "}
        <code>{"{input:Question}"}</code> to ask when it's used.
      </div>
      <div className="set-list">
        {prompts.length === 0 && <div className="set-hint">None yet.</div>}
        {prompts.map((p, i) => (
          <div key={`${p.name}-${i}`} className="set-item">
            <div>
              <div>
                {p.name} {p.submit && <span className="set-hint">· sends</span>}
                {p.keybinding && <span className="kbd small">{prettyChord(normalizeChord(p.keybinding))}</span>}
              </div>
              <div className="set-hint mono prompt-preview">{p.text}</div>
            </div>
            <span>
              <button
                onClick={() => {
                  setEditing(i);
                  setDraft({ name: p.name, text: p.text, submit: !!p.submit, keybinding: p.keybinding ?? "" });
                }}
              >
                Edit
              </button>
              <button onClick={() => save(["prompts"], prompts.filter((_, j) => j !== i))}>Remove</button>
            </span>
          </div>
        ))}
      </div>
      <div className="set-form">
        <input placeholder="Name" value={draft.name} onChange={(e) => setDraft({ ...draft, name: e.target.value })} />
        <input placeholder="Shortcut, e.g. Ctrl+Alt+1" value={draft.keybinding} onChange={(e) => setDraft({ ...draft, keybinding: e.target.value })} />
        <label className="set-check">
          <input type="checkbox" checked={draft.submit} onChange={(e) => setDraft({ ...draft, submit: e.target.checked })} /> Send (press Enter)
        </label>
      </div>
      <div className="set-form">
        <textarea className="grow mono" rows={5} spellCheck={false} placeholder="Prompt text, e.g. Review {selection} for bugs. Focus on {input:What to check}." value={draft.text} onChange={(e) => setDraft({ ...draft, text: e.target.value })} />
      </div>
      <div className="set-form">
        <button onClick={add} disabled={!draft.name.trim() || !draft.text}>
          {editing !== null ? "Save changes" : "Add prompt"}
        </button>
        {editing !== null && (
          <button
            onClick={() => {
              setEditing(null);
              setDraft(empty);
            }}
          >
            Cancel
          </button>
        )}
      </div>
      <h2>Project prompts</h2>
      <div className="set-hint">
        Put prompts for a repository in its <code>hivetty.json</code> (or <code>.hivetty.json</code>), next to its commands:
      </div>
      <pre className="set-code">{`{
  "prompts": [
    { "name": "Write tests", "text": "Write tests for {selection}. Use the existing test style.", "submit": true },
    { "name": "Fix issue", "text": "Fix issue #{input:Issue number}. Read CONTRIBUTING.md first." }
  ]
}`}</pre>
      {sources.length === 0 ? (
        <div className="set-hint">No project prompts for the focused pane.</div>
      ) : (
        sources.map((src) => (
          <div key={src} className="set-list">
            <div className="set-hint mono">{src}</div>
            {project
              .filter((p) => p.source === src)
              .map((p) => (
                <div key={p.name} className="set-item">
                  <div>
                    <div>{p.name}</div>
                    <div className="set-hint mono prompt-preview">{p.text}</div>
                  </div>
                </div>
              ))}
          </div>
        ))
      )}
    </section>
  );
}
