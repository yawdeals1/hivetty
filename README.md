<p align="center">
  <img src="assets-logo.svg" alt="Hivetty" width="96">
</p>

<h1 align="center">Hivetty</h1>

<p align="center">A Windows terminal for running many AI coding agents at once.</p>

Hivetty is a desktop terminal built with Rust, Tauri 2 and xterm.js. It's made for running several
coding agents side by side (Claude Code, Codex, Gemini CLI, Copilot, Cursor, OpenCode). It tells
you when one of them needs you, and it can keep their shells running after you close the window.

## Features

- **Workspaces, tabs and split panes.** You can drag to reorder tabs and workspaces.
- **Agent notifications.** Hooks for six coding agents send a notification and play a chime
  when a pane you aren't looking at needs attention. `hivetty jump` takes you to the most recent
  unread one.
- **Notification rules** (Settings → Notifications). You choose which events chime and which pop
  up a Windows notification (agent needs you, agent finished, other). You can also set daily
  quiet hours and mute a workspace from its right-click menu.
- **Workspace templates.** Save a layout, for example an agent on the left, a dev server top right
  and a browser bottom right, with each pane's command and URL. You can reapply it to any folder
  from the ▾ next to + in the sidebar, the command palette, or `hivetty template apply <name>`.
- **First-run setup.** A welcome screen checks for Claude Code and Codex, offers to install the
  notification hooks and put `hivetty` on `PATH`, and lists the main shortcuts. You can reopen it
  with "Welcome & Setup" in the command palette.
- **Agent status board** (Ctrl+Shift+A). Every agent in one grid: working, waiting for
  approval, finished or idle, with elapsed time, branch, last message and token use. The
  sidebar shows the same states per workspace.
- **Answer permission prompts without switching.** When an agent asks for approval, the toast,
  the "Needs you" menu and the board offer Allow / Always / Deny. They send the agent's own keys
  (`1` / `2` / Esc for Claude Code, `y` / `a` / Esc for Codex) to that pane.
- **One-click agent worktrees** (Ctrl+Alt+Shift+N). "New agent workspace" creates a branch and
  a git worktree next to the repository (`<repo>.worktrees\<branch>`), opens a workspace there
  and starts Claude Code or Codex. Parallel agents never edit each other's checkout. "Remove
  worktree…" closes it and deletes the folder (and the branch, if you choose). It warns about
  uncommitted changes and unmerged commits first.
- **Diff review pane** (Ctrl+Shift+G). Shows the working-tree diff and updates as the agent
  edits. Stage, unstage or revert per hunk or per file, or send a hunk to the agent with a
  comment. The header also shows the project's lines of code by language.
- **Token and cost usage.** Read from Claude Code and Codex logs, per session and per workspace
  in the sidebar, and per account (current 5-hour block, today, 7 days) on the board. Codex
  plan limits show as a percentage of each window. Cost is an estimate at API list prices.
- **Broadcast input** (Ctrl+Shift+M). Type once and send it to the panes you pick, for example
  "run the tests" to five agents.
- **Prompt library** (Ctrl+Alt+P). Saved prompts and task templates, for you and per project
  (in the project's `hivetty.json`), inserted into the focused terminal from the picker or the
  command palette. Placeholders fill in the selected text, clipboard, folder, git branch and
  date, and `{input:Question}` asks when you use one. Select text and run "Save Selection as
  Prompt" to keep it. A prompt can press Enter for you or wait for you to edit it.
- **Command history timeline** (Ctrl+Shift+J). Every command a pane ran, from the shell's
  prompt marks (OSC 133): exit code, start time and duration. Click one to scroll to it and
  select its output, or copy the output or run it again. Ctrl+Shift+↑/↓ jumps between
  commands in the terminal.
- **Search all panes** (Ctrl+Alt+F). Searches the scrollback of every terminal at once and
  jumps to the match, across workspaces and tabs.
- **Session recording** (Ctrl+Alt+Shift+R, or `hivetty record start|stop`). Records a pane's
  output (never your keystrokes) to an asciicast `.cast` file in `Documents\Hivetty\recordings`.
  Replay it in Hivetty (Ctrl+click the path, `hivetty open file.cast`, or "Replay a
  Recording…"), or share it with asciinema.
- **Inline images.** Programs can print Sixel images (`chafa -f sixel`, `img2sixel`, matplotlib
  sixel backends) right in the terminal. The iTerm2 protocol works too, but ConPTY doesn't
  reserve room for those images, so text printed after one can cover it; prefer Sixel.
- **Fast ConPTY.** Hivetty ships Microsoft's ConPTY (`conpty.dll` + `OpenConsole.exe`, the one
  Windows Terminal uses) and uses it instead of the one built into Windows: 3–10× faster when a
  program prints a lot, and it passes Sixel images through. Turn it off in Settings → Terminal.
- **Quake-style global hotkey.** Set one in Settings → Terminal → Window (for example Ctrl+`)
  to bring Hivetty to the front from any app and hide it again.
- **Persistent sessions.** A detached session host (`hivetty-host`) owns the ConPTYs, so shells
  and agents keep running after the app closes. On the next launch Hivetty reattaches and
  replays the output you missed.
- **tmux shim.** Inside Hivetty, a `tmux.exe` compatibility shim is on `PATH`. Tools that drive
  tmux, like Claude Code agent teams, get real Hivetty splits instead.
- **Browser panes.** You can open a web page in a pane and drive it from the CLI (open,
  snapshot, click, fill, eval, screenshot). It can optionally import cookies from a local
  Chrome, Edge or Brave profile.
- **SSH workspaces.** Uses the system OpenSSH client, so your keys, agent and `~/.ssh/config`
  aliases all work. You can upload files by dropping them on a pane.
- **Scriptable CLI.** `hivetty` controls everything from any shell or agent, and `--json`
  gives machine-readable output.
- **Secret redaction.** Values that look like secrets are masked before session files and
  scrollback are written to disk.
- **Custom commands per project.** Define them in a project's `hivetty.json`.
- **Light and dark themes.** There are dark and light terminal and interface themes. With
  "Follow Windows" (Settings → Appearance), Hivetty switches between a dark pair and a light pair
  of themes when Windows changes app mode.
- **Image paste and in-app updates.** Updates come on a stable or nightly channel.

## Install

Download the latest `Hivetty_<version>_x64-setup.exe` (or the `.msi`) from
[Releases](https://github.com/yawdeals1/hivetty/releases/latest).

The installer is per-machine, so it asks for administrator permission. It also puts `hivetty`
on your `PATH`. Your settings and sessions in `%APPDATA%\Hivetty` are kept on uninstall.

Requires Windows 10 or 11 (x64).

## Using the CLI

```powershell
hivetty hooks setup            # install notification hooks for every detected agent
hivetty hooks setup --agent claude
hivetty ls                     # list workspaces, tabs and panes
hivetty new --name api -- claude
hivetty split right            # split the current pane
hivetty split down --url http://localhost:3000   # browser pane
hivetty send --pane <id> npm test   # type into a pane (ids from `hivetty ls`)
hivetty read --pane <id>       # print a pane's screen
hivetty notify --title CI Build finished
hivetty ssh user@host --cwd ~/app
hivetty template apply "Agent + dev"   # new workspace from a saved template, in this folder
hivetty config path            # where the settings file lives
hivetty update check
```

Run `hivetty --help` (or `hivetty <command> --help`) for the full list.

## Configuration

Settings live in `%APPDATA%\Hivetty\hivetty.json`. The file is JSONC, so comments and trailing
commas are allowed. Your editor can autocomplete it using
[`schemas/hivetty.schema.json`](schemas/hivetty.schema.json).

You can put a `hivetty.json` or `.hivetty.json` in a project folder to define custom commands
and prompts.
Hivetty looks for it from the pane's current directory up to the root.
See [`schemas/hivetty-project.schema.json`](schemas/hivetty-project.schema.json).

Shell integration scripts for PowerShell and bash are in [`shell-integration/`](shell-integration).

## Building from source

Prerequisites: [Rust](https://rustup.rs) (stable), Node.js 24, [pnpm](https://pnpm.io), and the
[Tauri 2 prerequisites for Windows](https://v2.tauri.app/start/prerequisites/) (WebView2 and the
MSVC build tools).

```powershell
pnpm install
pnpm dev        # run in development
pnpm build      # build NSIS + MSI installers
cargo test      # run the Rust tests
```

## Project layout

| Path | What it is |
| --- | --- |
| `src-tauri/` | The desktop app (Tauri 2) |
| `ui/` | The front end (React, xterm.js, Zustand) |
| `crates/hivetty-core/` | Shared logic: layout, sessions, config, protocol, redaction, ssh |
| `crates/hivetty-cli/` | The `hivetty` CLI and the `tmux` shim |
| `crates/hivetty-host/` | The detached session host |
| `schemas/` | JSON schemas for the config files |
| `packaging/winget/` | winget manifests |
| `docs/RELEASING.md` | How releases and auto-updates work |

## Contributing

Issues and pull requests are welcome. For anything bigger than a small fix, please open an issue
first so we can agree on the approach.

## License

[MIT](LICENSE)
