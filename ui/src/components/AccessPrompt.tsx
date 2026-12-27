import { useEffect, useState } from "react";
import { listen } from "@tauri-apps/api/event";
import { api } from "../lib/api";
import { useStore } from "../state/store";
import type { AccessRequest } from "../types";

/** Buttons work only after the prompt has been up this long, so a click or key meant for
 * something else can't answer it. */
const ARM_MS = 700;

/** A program wants to do something outside its own workspace: ask. */
export function AccessPrompt() {
  const [list, setList] = useState<AccessRequest[]>([]);
  const [armed, setArmed] = useState<string | null>(null);
  useEffect(() => {
    const un = listen<AccessRequest[]>("access-prompts", (e) => setList(e.payload));
    void api.accessPrompts().then(setList).catch(() => {});
    return () => void un.then((f) => f());
  }, []);
  const p = list[0];
  const id = p?.id;
  // Browser panes are native views drawn above the page: hide them while asking.
  useEffect(() => {
    useStore.getState().set({ asking: !!id });
    if (!id) return;
    const t = setTimeout(() => setArmed(id), ARM_MS);
    return () => clearTimeout(t);
  }, [id]);
  if (!p) return null;
  const ready = armed === p.id;
  const answer = (c: "once" | "remember" | "deny") => void api.accessAnswer(p.id, c);
  return (
    <div className="overlay-backdrop access-backdrop">
      <div className="access" role="alertdialog" aria-modal="true" aria-label="Permission needed" key={p.id}>
        <h2>Allow this?</h2>
        <p>
          <b>{p.who}</b> wants to {p.action}.
        </p>
        {p.detail && <pre className="perm-text">{p.detail}</pre>}
        <div className="access-actions">
          {list.length > 1 && <span className="dim">{list.length - 1} more waiting</span>}
          <span className="spacer" />
          <button disabled={!ready} onClick={() => answer("deny")}>Deny</button>
          {p.remember && <button disabled={!ready} onClick={() => answer("remember")}>{p.remember}</button>}
          <button className="primary" disabled={!ready} onClick={() => answer("once")}>Allow once</button>
        </div>
      </div>
    </div>
  );
}
