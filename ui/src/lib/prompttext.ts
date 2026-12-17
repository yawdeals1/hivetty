// Prompt placeholders (pure, so they're unit-tested).

/** {input} / {input:Question} placeholders, in order, without duplicates. */
export function promptQuestions(text: string): string[] {
  const out: string[] = [];
  for (const m of text.matchAll(/\{input(?::([^}]*))?\}/g)) {
    const q = (m[1] ?? "").trim() || "Input";
    if (!out.includes(q)) out.push(q);
  }
  return out;
}

export interface FillContext {
  selection: string;
  clipboard: string;
  cwd: string;
  branch: string;
  date: string;
  answers: Record<string, string>;
}

/** Replace placeholders. Unknown {names} are left alone (prompts often contain code). */
export function fillPrompt(text: string, ctx: FillContext): string {
  return text.replace(/\{(selection|clipboard|cwd|branch|date|input)(?::([^}]*))?\}/g, (all, name: string, arg?: string) => {
    switch (name) {
      case "selection":
        return ctx.selection;
      case "clipboard":
        return ctx.clipboard;
      case "cwd":
        return ctx.cwd;
      case "branch":
        return ctx.branch;
      case "date":
        return ctx.date;
      case "input":
        return ctx.answers[(arg ?? "").trim() || "Input"] ?? "";
    }
    return all;
  });
}

