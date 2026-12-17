// Saved prompts and task templates: filled in and pasted into the focused terminal.
import { api } from "./api";
import { focusTerminal, terminalEntry } from "./terminals";
import { focusedPane, useStore } from "../state/store";
import type { Id, Prompt } from "../types";
import { fillPrompt, promptQuestions } from "./prompttext";
export { fillPrompt, promptQuestions };

const st = () => useStore.getState();

export const promptActionId = (p: Prompt) => `prompt.${p.source ?? "user"}.${p.name}`;

/** Ask the {input} questions in a dialog; null if cancelled. */
function ask(questions: string[]): Promise<string[] | null> {
  if (!questions.length) return Promise.resolve([]);
  return new Promise((resolve) => st().set({ overlay: "promptInput", promptInput: { questions, resolve } }));
}

/** Fill a prompt in and paste it into a terminal (default: the focused one). */
export async function insertPrompt(p: Prompt, paneId?: Id) {
  const model = st().model;
  const pane = paneId ? model.panes[paneId] : focusedPane(model);
  if (!pane || pane.kind.type !== "terminal") return;
  const entry = terminalEntry(pane.id);
  if (!entry) return;
  const selection = entry.term.getSelection();
  const needs = (k: string) => p.text.includes(`{${k}}`);
  const clipboard = needs("clipboard") ? await navigator.clipboard.readText().catch(() => "") : "";
  const questions = promptQuestions(p.text);
  const answers = await ask(questions);
  if (answers === null) {
    focusTerminal(pane.id);
    return;
  }
  const text = fillPrompt(p.text, {
    selection,
    clipboard,
    cwd: pane.cwd ?? "",
    branch: pane.git?.branch ?? "",
    date: new Date().toLocaleDateString(undefined, { year: "numeric", month: "2-digit", day: "2-digit" }),
    answers: Object.fromEntries(questions.map((q, i) => [q, answers[i] ?? ""])),
  });
  entry.term.clearSelection();
  // paste() uses bracketed paste when the program asked for it (agents, PSReadLine), so a
  // multi-line prompt arrives as one block instead of running line by line
  entry.term.paste(text);
  if (p.submit) {
    // let the program take the paste before Enter arrives
    await new Promise((r) => setTimeout(r, 120));
    await api.ptyWrite(pane.id, "\r");
  }
  focusTerminal(pane.id);
}

/** Save `text` as a prompt in hivetty.json (replacing one with the same name). */
export async function savePrompt(p: Prompt) {
  const cur = st().config?.config.prompts ?? [];
  const clean: Prompt = { name: p.name.trim(), text: p.text };
  if (p.submit) clean.submit = true;
  if (p.description?.trim()) clean.description = p.description.trim();
  if (p.keybinding?.trim()) clean.keybinding = p.keybinding.trim();
  const next = [...cur.filter((x) => x.name !== clean.name), clean];
  await api.configSet(["prompts"], next);
}
