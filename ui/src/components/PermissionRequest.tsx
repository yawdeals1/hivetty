import { useState } from "react";
import { api } from "../lib/api";
import type { Pane, ToolRequest } from "../types";

/** Exactly what an agent asks to do: the command, the change to a file, or the raw input. */
function Detail({ req }: { req: ToolRequest }) {
  const [full, setFull] = useState<ToolRequest | null>(null);
  const r = full ?? req;
  return (
    <div className="perm-detail">
      <div className="perm-head">
        <b>{r.tool}</b>
        {r.target && <span className="perm-target">{r.target}</span>}
      </div>
      <pre className={`perm-text ${r.kind}`} tabIndex={0} aria-label="What will run">
        {r.kind === "diff"
          ? r.text.replace(/\n$/, "").split("\n").map((l, i) => (
              <span key={i} className={l[0] === "+" ? "add" : l[0] === "-" ? "del" : ""}>
                {l + "\n"}
              </span>
            ))
          : r.text}
      </pre>
      {r.truncated && (
        <button className="att-link" onClick={() => void api.agentRequest(r.id).then((f) => f && setFull(f))}>
          Only the beginning is shown. Show all
        </button>
      )}
      {r.fields?.map(([k, v]) => (
        <div key={k} className="perm-field">
          {k}: {v}
        </div>
      ))}
      {r.note && <div className="perm-note">The agent says: {r.note}</div>}
    </div>
  );
}

/** Permission prompts of a pane, with buttons that answer that very prompt. */
export function PermissionRequests({ pane, onOpen }: { pane: Pane; onOpen: () => void }) {
  const [error, setError] = useState<string | null>(null);
  const answer = (prompt: string, c: "allow" | "always" | "deny") => {
    setError(null);
    api.agentAnswer(pane.id, prompt, c).catch((e) => setError(String(e)));
  };
  const requests = pane.requests ?? [];
  const prompt = pane.status?.prompt;
  return (
    <>
      {requests.map((r) => (
        // keyed by request: a click that started on one can't land on the next
        <div key={r.id} className="perm">
          <Detail req={r} />
          <div className="att-answer" role="group" aria-label={`Answer ${r.tool}`}>
            <button className="primary" onClick={() => answer(r.id, "allow")}>Allow once</button>
            {r.always && <button title={r.always} onClick={() => answer(r.id, "always")}>Always</button>}
            <button className="danger" onClick={() => answer(r.id, "deny")}>Deny</button>
          </div>
          {r.always && <div className="perm-note">Always: {r.always}</div>}
        </div>
      ))}
      {!requests.length && (
        <div className="att-answer" key={prompt ?? "open"} role="group" aria-label="Answer without switching">
          {prompt ? (
            <>
              <button className="primary" onClick={() => answer(prompt, "allow")}>Allow once</button>
              {pane.status?.agent === "codex" && <button title="Codex won't ask again for this command in this session" onClick={() => answer(prompt, "always")}>Always</button>}
              <button className="danger" onClick={() => answer(prompt, "deny")}>Deny</button>
            </>
          ) : (
            <button onClick={onOpen}>Answer in the terminal</button>
          )}
        </div>
      )}
      {error && <div className="perm-error" role="alert">{error}</div>}
    </>
  );
}
