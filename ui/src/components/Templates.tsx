// Workspace templates: save the active workspace's tabs and splits, then lay them out again on
// any folder (sidebar ▾ menu, the command palette, or Settings → Templates).
import { useEffect, useState } from "react";
import { api } from "../lib/api";
import { commandsOf } from "../lib/marks";
import { terminalEntry } from "../lib/terminals";
import { activeWorkspace, focusedPane, useStore } from "../state/store";
import { closeOverlay } from "./Overlays";
import type { CapturedTemplate, Id, TemplateNode, WorkspaceTemplate } from "../types";

const NO_TEMPLATES: WorkspaceTemplate[] = [];

/** Pick a folder and lay `t` out there as a new workspace. */
export async function applyTemplate(t: WorkspaceTemplate) {
  const s = useStore.getState();
  const near = focusedPane(s.model);
  const folder = await api.pickFolder(`Folder for “${t.name}”`, activeWorkspace(s.model)?.folder ?? near?.local_cwd ?? undefined);
  if (!folder) return;
  try {
    await api.templateApply(t, folder);
  } catch (e) {
    window.alert(String(e));
  }
}

export async function saveTemplates(list: WorkspaceTemplate[]) {
  await api.configSet(["templates"], list.length ? list : undefined);
}

/** Terminal/browser leaves in the order the backend lists their panes. */
function leaves(t: WorkspaceTemplate): TemplateNode[] {
  const out: TemplateNode[] = [];
  const walk = (n: TemplateNode) => {
    if (n.type === "split") {
      walk(n.a);
      walk(n.b);
    } else if (n.type === "terminal" || n.type === "browser") out.push(n);
  };
  t.tabs.forEach((tab) => walk(tab.layout));
  return out;
}

/** The command running in a pane now (an agent, a dev server), from shell-integration marks. */
function runningCommand(pane: Id): { running?: string; last?: string } {
  const e = terminalEntry(pane);
  if (!e) return {};
  const cmds = commandsOf(e.term);
  const last = cmds[cmds.length - 1];
  if (!last?.command) return {};
  return last.output && !last.end ? { running: last.command } : { last: last.command };
}

function leafLabel(n: TemplateNode): string {
  if (n.type === "terminal") return n.cwd ? `Terminal in ${n.cwd}` : "Terminal";
  if (n.type === "browser") return "Browser";
  if (n.type === "diff") return "Changes";
  return "";
}

/** A small drawing of a tab's splits. */
export function LayoutPreview({ node, numbers }: { node: TemplateNode; numbers?: Map<TemplateNode, number> }) {
  if (node.type === "split") {
    const r = Math.round((node.ratio ?? 0.5) * 100);
    return (
      <div className={`tpl-split ${node.axis}`}>
        <div style={{ flex: `${r} 1 0` }}>
          <LayoutPreview node={node.a} numbers={numbers} />
        </div>
        <div style={{ flex: `${100 - r} 1 0` }}>
          <LayoutPreview node={node.b} numbers={numbers} />
        </div>
      </div>
    );
  }
  const num = numbers?.get(node);
  const what = node.type === "terminal" ? node.command || "shell" : node.type === "browser" ? node.url.replace(/^https?:\/\//, "") : "changes";
  return (
    <div className={`tpl-leaf ${node.type}`} title={what}>
      {num !== undefined && <b>{num}</b>}
      <span>{what}</span>
    </div>
  );
}

export function SaveTemplateDialog() {
  const ws = useStore((s) => activeWorkspace(s.model));
  const existing = useStore((s) => s.config?.config.templates) ?? NO_TEMPLATES;
  const [captured, setCaptured] = useState<CapturedTemplate | null>(null);
  const [name, setName] = useState(ws?.name ?? "");
  const [values, setValues] = useState<string[]>([]);
  const [hints, setHints] = useState<string[]>([]);
  const [err, setErr] = useState("");

  useEffect(() => {
    if (!ws) return;
    api
      .templateCapture(ws.id, ws.name)
      .then((c) => {
        const ls = leaves(c.template);
        const vals: string[] = [];
        const hs: string[] = [];
        ls.forEach((n, i) => {
          if (n.type === "browser") {
            vals.push(n.url);
            hs.push("");
          } else if (n.type === "terminal") {
            const r = runningCommand(c.panes[i]);
            vals.push(n.command ?? r.running ?? "");
            hs.push(r.last ? `last: ${r.last}` : "e.g. claude, pnpm dev");
          }
        });
        setCaptured(c);
        setValues(vals);
        setHints(hs);
      })
      .catch((e) => setErr(String(e)));
  }, [ws?.id]);

  if (!ws) return null;
  const ls = captured ? leaves(captured.template) : [];
  const numbers = new Map(ls.map((n, i) => [n, i + 1]));
  const replacing = existing.some((t) => t.name === name.trim());

  const build = (): WorkspaceTemplate | null => {
    if (!captured) return null;
    let i = 0;
    const map = (n: TemplateNode): TemplateNode => {
      if (n.type === "split") return { ...n, a: map(n.a), b: map(n.b) };
      if (n.type === "terminal") {
        const v = values[i++]?.trim();
        return { ...n, command: v || undefined };
      }
      if (n.type === "browser") {
        const v = values[i++]?.trim();
        return { ...n, url: v || n.url };
      }
      return n;
    };
    return { name: name.trim(), tabs: captured.template.tabs.map((t) => ({ ...t, layout: map(t.layout) })) };
  };

  const save = async () => {
    const t = build();
    if (!t || !t.name) return;
    try {
      await saveTemplates([...existing.filter((x) => x.name !== t.name), t]);
      closeOverlay();
    } catch (e) {
      setErr(String(e));
    }
  };

  return (
    <div className="overlay-backdrop" onMouseDown={closeOverlay}>
      <div
        className="palette prompt-form wide"
        onMouseDown={(e) => e.stopPropagation()}
        role="dialog"
        aria-label="Save workspace as template"
        onKeyDown={(e) => {
          if (e.key === "Escape") closeOverlay();
          if (e.key === "Enter" && e.ctrlKey) void save();
        }}
      >
        <div className="tpl-head">Save “{ws.name}” as a template</div>
        <label>
          <span>Template name</span>
          <input autoFocus value={name} placeholder="e.g. Agent + dev server" onChange={(e) => setName(e.target.value)} />
        </label>
        {captured && (
          <>
            <div className="tpl-tabs">
              {captured.template.tabs.map((t, i) => (
                <div key={i} className="tpl-tab">
                  <div className="tpl-tab-title">{t.title || `Tab ${i + 1}`}</div>
                  <div className="tpl-preview">
                    <LayoutPreview node={t.layout} numbers={numbers} />
                  </div>
                </div>
              ))}
            </div>
            <div className="set-hint">
              Each terminal runs its command when the template is applied. Folders are kept relative to {captured.base ? <code>{captured.base}</code> : "the workspace folder"}.
            </div>
            <div className="tpl-leaves">
              {ls.map((n, i) => (
                <label key={i} className="tpl-leaf-row">
                  <span>
                    <b>{i + 1}</b> {leafLabel(n)}
                  </span>
                  <input
                    value={values[i] ?? ""}
                    placeholder={n.type === "browser" ? "URL" : hints[i] || "command (optional)"}
                    spellCheck={false}
                    onChange={(e) => setValues((v) => v.map((x, j) => (j === i ? e.target.value : x)))}
                  />
                </label>
              ))}
            </div>
          </>
        )}
        {err && <div className="set-error">{err}</div>}
        <div className="prompt-actions">
          <span className="palette-hint">Apply it later from the ▾ next to + in the sidebar.</span>
          <button onClick={closeOverlay}>Cancel</button>
          <button className="primary" disabled={!captured || !name.trim()} onClick={() => void save()}>
            {replacing ? "Replace" : "Save template"}
          </button>
        </div>
      </div>
    </div>
  );
}

/** Settings → Templates. */
export function TemplatesSection() {
  const list = useStore((s) => s.config?.config.templates) ?? NO_TEMPLATES;
  const hasWs = useStore((s) => s.model.workspaces.length > 0);
  return (
    <section>
      <h2>Workspace templates</h2>
      <p className="set-hint set-lede">
        A template remembers a workspace's tabs, splits, terminal commands and browser URLs, and lays them out again on any folder. Save one from the
        workspace you have open, then apply it from the ▾ next to + in the sidebar or from the command palette.
      </p>
      <div className="set-actions">
        <button disabled={!hasWs} onClick={() => useStore.getState().set({ overlay: "saveTemplate" })}>
          Save current workspace as template…
        </button>
      </div>
      {list.length === 0 && <div className="set-hint">No templates yet.</div>}
      <div className="tpl-list">
        {list.map((t, i) => (
          <div key={`${t.name}-${i}`} className="tpl-card">
            <div className="tpl-card-head">
              <b>{t.name}</b>
              <span className="dim">
                {t.tabs.length} {t.tabs.length === 1 ? "tab" : "tabs"}
              </span>
              <span className="grow" />
              <button onClick={() => void applyTemplate(t)}>Apply to folder…</button>
              <button
                onClick={() => {
                  const n = window.prompt("Rename template", t.name)?.trim();
                  if (n && n !== t.name) void saveTemplates(list.map((x, j) => (j === i ? { ...x, name: n } : x)));
                }}
              >
                Rename
              </button>
              <button className="danger" onClick={() => void saveTemplates(list.filter((_, j) => j !== i))}>
                Delete
              </button>
            </div>
            <div className="tpl-tabs">
              {t.tabs.map((tab, k) => (
                <div key={k} className="tpl-tab">
                  <div className="tpl-tab-title">{tab.title || `Tab ${k + 1}`}</div>
                  <div className="tpl-preview">
                    <LayoutPreview node={tab.layout} />
                  </div>
                </div>
              ))}
            </div>
          </div>
        ))}
      </div>
    </section>
  );
}
