// Command history per terminal, from shell-integration marks (OSC 133, the FinalTerm/VS Code
// protocol Hivetty's pwsh/bash integration emits):
//   A = prompt starts, B = command input starts, C = command runs (output starts),
//   D;<exit> = command finished. OSC 633;E;<cmdline> (VS Code) gives the exact command line.
// Each mark is an xterm marker, so it follows its line as output scrolls and goes away when the
// line leaves the scrollback.
import type { IMarker, Terminal } from "@xterm/xterm";

export interface CommandMark {
  id: number;
  prompt: IMarker;
  input?: IMarker;
  /** column where the command text starts on the input line */
  inputX: number;
  output?: IMarker;
  end?: IMarker;
  command: string;
  exitCode?: number;
  started?: number;
  ended?: number;
}

const MAX = 1000;
let nextId = 1;

class Tracker {
  marks: CommandMark[] = [];
  /** command line announced by OSC 633;E for the command about to run */
  private pendingLine: string | null = null;
  private listeners = new Set<() => void>();

  constructor(private term: Terminal) {}

  private current(): CommandMark | undefined {
    return this.marks[this.marks.length - 1];
  }

  private changed() {
    for (const l of this.listeners) l();
  }

  subscribe(fn: () => void) {
    this.listeners.add(fn);
    return () => void this.listeners.delete(fn);
  }

  private marker(): IMarker | undefined {
    if (this.term.buffer.active.type !== "normal") return undefined;
    return this.term.registerMarker(0);
  }

  osc133(data: string) {
    const [kind, ...rest] = data.split(";");
    switch (kind) {
      case "A": {
        // a command that never ran (empty Enter, Ctrl+C at the prompt) isn't history
        const last = this.current();
        if (last && !last.output) {
          last.prompt.dispose();
          last.input?.dispose();
          this.marks.pop();
        }
        const m = this.marker();
        if (!m) return;
        this.marks.push({ id: nextId++, prompt: m, inputX: 0, command: "" });
        this.trim();
        break;
      }
      case "B": {
        const last = this.current();
        if (!last || last.input) return;
        last.input = this.marker();
        last.inputX = this.term.buffer.active.cursorX;
        break;
      }
      case "C": {
        const last = this.current();
        if (!last || last.output) return;
        last.output = this.marker();
        last.started = Date.now();
        last.command = this.pendingLine ?? this.readCommand(last);
        this.pendingLine = null;
        this.changed();
        break;
      }
      case "D": {
        const last = this.current();
        if (!last || !last.output || last.end) return;
        last.end = this.marker();
        last.ended = Date.now();
        const code = Number.parseInt(rest[0] ?? "", 10);
        if (Number.isFinite(code)) last.exitCode = code;
        this.changed();
        break;
      }
    }
  }

  osc633(data: string) {
    // VS Code's protocol: A-D mirror 133; E carries the command line (escaped).
    const [kind, ...rest] = data.split(";");
    if (kind === "E") this.pendingLine = unescape633(rest[0] ?? "");
    else if ("ABCD".includes(kind) && kind.length === 1) this.osc133(data);
  }

  /** Text typed after the prompt: from the B mark to the line before the output (wrapped lines joined). */
  private readCommand(m: CommandMark): string {
    const buf = this.term.buffer.active;
    const from = m.input?.line ?? m.prompt.line;
    const to = Math.max(from, (m.output?.line ?? from + 1) - 1);
    if (from < 0) return "";
    let text = "";
    for (let y = from; y <= to && y < buf.length; y++) {
      const line = buf.getLine(y);
      if (!line) break;
      let s = line.translateToString(true);
      if (y === from) s = s.slice(m.input ? m.inputX : 0);
      text += y > from && !line.isWrapped ? "\n" + s : s;
    }
    return text.trim();
  }

  private trim() {
    // drop marks whose lines left the scrollback, and keep at most MAX
    while (this.marks.length && (this.marks[0].prompt.isDisposed || this.marks.length > MAX)) {
      const m = this.marks.shift()!;
      for (const k of [m.prompt, m.input, m.output, m.end]) k?.dispose();
    }
  }

  /** Commands that ran and are still in the scrollback, oldest first. */
  commands(): CommandMark[] {
    this.trim();
    return this.marks.filter((m) => m.output && !m.output.isDisposed && m.output.line >= 0);
  }
}

function unescape633(s: string): string {
  return s.replace(/\\x([0-9a-fA-F]{2})|\\\\/g, (_all, hex) => (hex ? String.fromCharCode(parseInt(hex, 16)) : "\\"));
}

const trackers = new WeakMap<Terminal, Tracker>();

/** Start tracking command marks in a terminal (call once, before output arrives). */
export function trackMarks(term: Terminal) {
  const t = new Tracker(term);
  trackers.set(term, t);
  term.parser.registerOscHandler(133, (data) => {
    t.osc133(data);
    return false;
  });
  term.parser.registerOscHandler(633, (data) => {
    t.osc633(data);
    return false;
  });
}

export function commandsOf(term: Terminal): CommandMark[] {
  return trackers.get(term)?.commands() ?? [];
}

export function onMarksChanged(term: Terminal, fn: () => void): () => void {
  return trackers.get(term)?.subscribe(fn) ?? (() => {});
}

/** Lines [first, last] of a command's output (last = the line before its end mark). */
export function outputRange(term: Terminal, m: CommandMark): [number, number] | null {
  if (!m.output || m.output.line < 0) return null;
  const first = m.output.line;
  const endLine = m.end && m.end.line >= 0 ? m.end.line - 1 : term.buffer.active.baseY + term.buffer.active.cursorY - 1;
  return [first, Math.max(first - 1, endLine)];
}

/** A command's output as plain text. */
export function outputText(term: Terminal, m: CommandMark): string {
  const r = outputRange(term, m);
  if (!r) return "";
  const buf = term.buffer.normal;
  let text = "";
  for (let y = r[0]; y <= r[1] && y < buf.length; y++) {
    const line = buf.getLine(y);
    if (!line) break;
    const s = line.translateToString(true);
    text += y > r[0] && !line.isWrapped ? "\n" + s : s;
  }
  return text.replace(/\s+$/, "");
}

/** Scroll so the command's prompt line is at the top and select its output. */
export function revealCommand(term: Terminal, m: CommandMark, select = true) {
  const top = m.prompt.line >= 0 ? m.prompt.line : m.output?.line ?? 0;
  term.scrollToLine(Math.max(0, top));
  const r = outputRange(term, m);
  if (select && r && r[1] >= r[0]) term.selectLines(r[0], r[1]);
  else term.clearSelection();
}

/** The command before/after the one at the top of the viewport (Ctrl+Shift+↑/↓). */
export function adjacentCommand(term: Terminal, dir: -1 | 1): CommandMark | undefined {
  const cmds = commandsOf(term);
  const top = term.buffer.active.viewportY;
  if (dir < 0) {
    for (let i = cmds.length - 1; i >= 0; i--) if (cmds[i].prompt.line >= 0 && cmds[i].prompt.line < top) return cmds[i];
    return undefined;
  }
  return cmds.find((c) => c.prompt.line > top);
}
