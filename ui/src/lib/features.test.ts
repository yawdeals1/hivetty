// Prompt placeholders, command marks from OSC 133 and asciicast parsing.
import { describe, expect, it } from "vitest";
import { Terminal } from "@xterm/headless";
import { fillPrompt, promptQuestions } from "./prompttext";
import { commandsOf, outputText, trackMarks, adjacentCommand } from "./marks";
import { compressTimes, parseCast } from "./cast";

const write = (t: Terminal, s: string) => new Promise<void>((r) => t.write(s, r));

describe("prompts", () => {
  it("lists input questions once, in order", () => {
    expect(promptQuestions("Fix #{input:Issue} in {input:Area}, see {input:Issue} and {input}")).toEqual(["Issue", "Area", "Input"]);
    expect(promptQuestions("no inputs {selection}")).toEqual([]);
  });

  it("fills placeholders and leaves unknown braces alone", () => {
    const out = fillPrompt("Review {selection} on {branch} in {cwd} ({date}) for {input:Focus}; keep {curly} and {input}", {
      selection: "fn main()",
      clipboard: "",
      cwd: "C:\\repo",
      branch: "feat/x",
      date: "2026-12-17",
      answers: { Focus: "bugs", Input: "" },
    });
    expect(out).toBe("Review fn main() on feat/x in C:\\repo (2026-12-17) for bugs; keep {curly} and ");
  });
});

describe("command marks", () => {
  const E = "\x1b]133;";
  const ST = "\x07";
  const prompt = (cmd: string) => `${E}A${ST}PS C:\\> ${E}B${ST}${cmd}\r\n${E}C${ST}`;

  it("records commands, output and exit codes", async () => {
    const t = new Terminal({ cols: 60, rows: 10, allowProposedApi: true });
    trackMarks(t as never);
    await write(t, prompt("echo hi") + "hi\r\n" + `${E}D;0${ST}`);
    await write(t, prompt("dir nope") + "Cannot find path\r\nsecond line\r\n" + `${E}D;1${ST}`);
    // pressing Enter on an empty prompt (no C) isn't a command
    await write(t, `${E}A${ST}PS C:\\> ${E}B${ST}\r\n`);
    await write(t, prompt("git status") + "clean\r\n" + `${E}D;0${ST}${E}A${ST}PS C:\\> ${E}B${ST}`);
    const cmds = commandsOf(t as never);
    expect(cmds.map((c) => c.command)).toEqual(["echo hi", "dir nope", "git status"]);
    expect(cmds.map((c) => c.exitCode)).toEqual([0, 1, 0]);
    expect(outputText(t as never, cmds[1])).toBe("Cannot find path\nsecond line");
    expect(outputText(t as never, cmds[0])).toBe("hi");
  });

  it("joins wrapped command lines and prefers OSC 633;E", async () => {
    const t = new Terminal({ cols: 20, rows: 10, allowProposedApi: true });
    trackMarks(t as never);
    const long = "echo " + "x".repeat(30);
    await write(t, prompt(long) + `${E}D;0${ST}`);
    await write(t, `${E}A${ST}$ ${E}B${ST}ls\r\n\x1b]633;E;ls -la\\x3b pwd${ST}${E}C${ST}${E}D;0${ST}`);
    const cmds = commandsOf(t as never);
    expect(cmds[0].command).toBe(long);
    expect(cmds[1].command).toBe("ls -la; pwd");
  });

  it("finds the command above the viewport", async () => {
    const t = new Terminal({ cols: 40, rows: 5, allowProposedApi: true });
    trackMarks(t as never);
    for (let i = 0; i < 6; i++) await write(t, prompt(`cmd${i}`) + "out\r\nout\r\n" + `${E}D;0${ST}`);
    // 5 rows: cmd5's prompt is still on screen, so "previous" is the one above the viewport
    const prev = adjacentCommand(t as never, -1);
    expect(prev?.command).toBe("cmd4");
    t.scrollToLine(prev!.prompt.line);
    expect(adjacentCommand(t as never, -1)?.command).toBe("cmd3");
    expect(adjacentCommand(t as never, 1)?.command).toBe("cmd5");
  });
});

describe("asciicast", () => {
  it("parses v2 and caps idle time", () => {
    const c = parseCast(['{"version": 2, "width": 100, "height": 30, "title": "t"}', '[0.5, "o", "a"]', '[10.5, "o", "b"]', '[11, "r", "90x20"]', '[12, "o", "trunc'].join("\n"));
    expect(c.cols).toBe(100);
    expect(c.events.length).toBe(3);
    expect(compressTimes(c.events)).toEqual([0.5, 2.5, 3]);
  });

  it("parses v3 relative times", () => {
    const c = parseCast(['{"version": 3, "term": {"cols": 80, "rows": 24}}', "# comment", '[0.1, "o", "a"]', '[0.2, "o", "b"]'].join("\n"));
    expect(c.rows).toBe(24);
    expect(c.events.map((e) => e[0])).toEqual([0.1, expect.closeTo(0.3, 5)]);
  });
});
