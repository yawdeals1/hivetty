import { useEffect, useMemo, useRef, useState } from "react";
import { api } from "../lib/api";
import { useStore } from "../state/store";
import { agentLabel, locatePanes, STATE_LABELS } from "../lib/agents";
import type { Id } from "../types";

/** Type once, send to several terminals: a bar under the panes with the targets as toggles.
 * Enter sends (and presses Enter in each pane), Shift+Enter adds a line, Esc closes. */
export function BroadcastBar() {
  const model = useStore((s) => s.model);
  const targets = useStore((s) => s.broadcast.panes);
  const [text, setText] = useState("");
  const [submit, setSubmit] = useState(true);
  const [allWs, setAllWs] = useState(false);
  const [sent, setSent] = useState<string | null>(null);
  const input = useRef<HTMLTextAreaElement>(null);

  const all = useMemo(() => locatePanes(model).filter((l) => l.pane.kind.type === "terminal" && !l.pane.exited), [model]);
  const active = model.active_workspace;
  const choices = allWs ? all : all.filter((l) => l.ws.id === active || targets.includes(l.pane.id));
  const live = targets.filter((t) => model.panes[t] && !model.panes[t].exited);

  useEffect(() => {
    input.current?.focus();
  }, []);

  const setTargets = (panes: Id[]) => useStore.getState().set({ broadcast: { open: true, panes } });
  const toggle = (id: Id) => setTargets(targets.includes(id) ? targets.filter((t) => t !== id) : [...targets, id]);
  const close = () => useStore.getState().set({ broadcast: { open: false, panes: targets } });

  const send = async () => {
    if (!text || live.length === 0) return;
    const n = await api.ptyBroadcast(live, text, submit);
    setSent(`Sent to ${n} pane${n === 1 ? "" : "s"}`);
    setTimeout(() => setSent(null), 2500);
    setText("");
  };

  return (
    <div className="broadcast-bar" role="region" aria-label="Broadcast input">
      <div className="bc-targets">
        <span className="bc-label">Broadcast to</span>
        {choices.map((l) => {
          const on = targets.includes(l.pane.id);
          const st = l.pane.status;
          return (
            <button key={l.pane.id} className={`bc-chip ${on ? "on" : ""}`} aria-pressed={on} onClick={() => toggle(l.pane.id)} title={`${l.ws.name} › ${l.tab}`}>
              {st && <span className={`dot ${st.state}`} title={STATE_LABELS[st.state]} />}
              {allWs || l.ws.id !== active ? `${l.ws.name} › ` : ""}
              {st ? agentLabel(st.agent) : l.tab}
            </button>
          );
        })}
        <span className="spacer" />
        <button className="bc-link" onClick={() => setTargets(choices.map((c) => c.pane.id))}>All</button>
        <button className="bc-link" onClick={() => setTargets([])}>None</button>
        <label className="bc-opt">
          <input type="checkbox" checked={allWs} onChange={(e) => setAllWs(e.target.checked)} /> Every workspace
        </label>
      </div>
      <div className="bc-input">
        <textarea
          ref={input}
          rows={Math.min(6, Math.max(1, text.split("\n").length))}
          value={text}
          placeholder={live.length ? `Type here, Enter sends to ${live.length} pane${live.length === 1 ? "" : "s"} · Shift+Enter for a new line` : "Pick the panes to send to"}
          onChange={(e) => setText(e.target.value)}
          onKeyDown={(e) => {
            e.stopPropagation();
            if (e.key === "Enter" && !e.shiftKey) {
              e.preventDefault();
              void send();
            } else if (e.key === "Escape") {
              e.preventDefault();
              close();
            }
          }}
        />
        <label className="bc-opt" title="Press Enter in each pane after the text">
          <input type="checkbox" checked={submit} onChange={(e) => setSubmit(e.target.checked)} /> Press Enter
        </label>
        <button className="primary" disabled={!text || live.length === 0} onClick={() => void send()}>Send</button>
        <button aria-label="Close broadcast" onClick={close}>×</button>
      </div>
      {sent && <div className="bc-sent" role="status">{sent}</div>}
    </div>
  );
}
