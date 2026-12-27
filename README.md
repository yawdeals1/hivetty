<p align="center">
  <img src="assets-logo.svg" alt="Hivetty" width="96">
</p>

<h1 align="center">Hivetty</h1>

<p align="center">A Windows terminal for running many AI coding agents at once.</p>

Hivetty is a desktop terminal built with Rust, Tauri 2 and xterm.js. It's made for running several
coding agents side by side (Claude Code, Codex, Gemini CLI, Copilot, Cursor, OpenCode). It tells
you when one of them needs you, and it can keep their shells running after you close the window.

<p align="center">
  <img src="docs/screenshots/workspace.png" alt="Hivetty with three workspaces in the sidebar, a file explorer, two terminals and a browser pane" width="900">
</p>

**Contents:** [Features](#features) · [Install](#install) ·
[Agent notification hooks](#agent-notification-hooks) · [CLI overview](#cli-overview) ·
[Configuration](#configuration) · [Building from source](#building-from-source)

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
  the "Needs you" menu and the board let you allow or deny it. For Claude Code they show the exact
  command or diff, and your answer goes back through its `PermissionRequest` hook, so it can only
  answer the prompt you clicked. "Always" appears when Claude Code offers a lasting permission, and
  says what it grants. Other agents are answered with their own keys (`y` / `a` / Esc for Codex),
  and only while that same prompt is waiting.
- **Agents stay in their own workspace.** A program in a pane can drive its own workspace and the
  ones it created. Reaching into another one, changing settings or importing cookies needs a click
  in the window. See [What programs may do](#what-programs-may-do).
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
  Recording…"), or share it with asciinema. Values that look like secrets are masked as it
  records; watch a recording before you share it, because no pattern catches everything.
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
- **Secret redaction.** Values that look like secrets are masked before session files,
  scrollback, recordings and logs are written to disk.
- **Custom commands per project.** Define them in a project's `hivetty.json`.
- **Light and dark themes.** There are dark and light terminal and interface themes. With
  "Follow Windows" (Settings → Appearance), Hivetty switches between a dark pair and a light pair
  of themes when Windows changes app mode.
- **Image paste and in-app updates.** Updates come on a stable or nightly channel.

<p align="center">
  <img src="docs/screenshots/diff-review.png" alt="The diff review pane next to a terminal, showing a working-tree diff with per-hunk stage, revert and send-to-agent buttons" width="900">
</p>

## Install

Download the latest `Hivetty_<version>_x64-setup.exe` (or the `.msi`) from
[Releases](https://github.com/yawdeals1/hivetty/releases/latest).

The installer is per-machine, so it asks for administrator permission. It also puts `hivetty`
on your `PATH`. Your settings and sessions in `%APPDATA%\Hivetty` are kept on uninstall.

Requires Windows 10 or 11 (x64).

On first launch a welcome screen checks which coding agents you have and offers to install their
notification hooks (see the next section) with one click.

## Agent notification hooks

Hivetty learns that an agent finished or is waiting for you through the agent's own hook system.
Each agent is set up to run one command, `hivetty notify --from-hook <agent>`, which reads the
hook's payload and marks the pane the agent runs in. That pane, its tab and its workspace light
up, a chime plays, and a Windows notification pops up if you aren't looking at that pane. The
same events drive the agent status board and the buttons that answer permission prompts.

### Set up

The welcome screen's **Set up agent notifications** button does this for you. From a terminal:

```powershell
hivetty hooks setup                  # every agent found on this machine
hivetty hooks setup --agent codex    # one agent, even if it wasn't detected
hivetty hooks status                 # which agents are hooked up, and where
hivetty hooks remove                 # take Hivetty's hooks out again
```

An agent counts as found when its program is on `PATH` or its config folder exists. Then restart
any agent sessions that are already running so they load the new hooks.

| Agent | `--agent` | File Hivetty edits | Events |
| --- | --- | --- | --- |
| Claude Code | `claude` | `~/.claude/settings.json` (or `$CLAUDE_CONFIG_DIR`) | `Notification`, `Stop`, `SessionStart`, `UserPromptSubmit`, `PermissionRequest` |
| Codex | `codex` | `~/.codex/hooks.json` (or `$CODEX_HOME`) | `Stop`, `PermissionRequest` |
| Gemini CLI | `gemini` | `~/.gemini/settings.json` | `AfterAgent`, `Notification`, `BeforeAgent` |
| Copilot CLI | `copilot` | `~/.copilot/hooks/hivetty.json` (or `$COPILOT_HOME`) | `agentStop`, permission and input `notification`s |
| Cursor CLI | `cursor` | `~/.cursor/hooks.json` | `stop` |
| OpenCode | `opencode` | `~/.config/opencode/plugins/hivetty.js` (or `$XDG_CONFIG_HOME`) | `session.idle`, `permission.asked` |

Things worth knowing:

- **Your existing hooks are kept.** Hivetty merges its entry next to yours, updates its own entry
  in place when you run setup again, and saves a `.hivetty-bak` copy of the file before changing
  it. `hivetty hooks remove` deletes only entries that call `hivetty notify --from-hook`.
- **The hooks are global but harmless outside Hivetty.** The command does nothing unless it runs
  inside a Hivetty pane (it checks `HIVETTY_PANE_ID`), so an agent you start in another terminal
  behaves as before.
- **Codex asks you to trust new hooks once.** After setup, open `/hooks` in Codex and trust the
  Hivetty hooks. Setup also removes the older `notify = [...]` hook from `~/.codex/config.toml`
  if an earlier version added it, so each turn isn't reported twice.
- **Choose what alerts you** in Settings → Notifications: which events chime and which show a
  Windows notification (agent needs you, agent finished, other), daily quiet hours, and muting a
  workspace from its right-click menu.

<p align="center">
  <img src="docs/screenshots/welcome.png" alt="The first-run welcome screen with notification hooks on for Claude Code, Codex, Gemini CLI, Copilot CLI, Cursor CLI and OpenCode" width="560">
</p>

### Doing it by hand

If you'd rather edit the config yourself, add the same command to the agent's hooks. For Claude
Code, in `~/.claude/settings.json`:

```json
{
  "hooks": {
    "Notification":     [{ "matcher": "", "hooks": [{ "type": "command", "command": "hivetty notify --from-hook claude", "timeout": 10 }] }],
    "Stop":             [{ "matcher": "", "hooks": [{ "type": "command", "command": "hivetty notify --from-hook claude", "timeout": 10 }] }],
    "SessionStart":     [{ "matcher": "", "hooks": [{ "type": "command", "command": "hivetty notify --from-hook claude", "timeout": 10 }] }],
    "UserPromptSubmit": [{ "matcher": "", "hooks": [{ "type": "command", "command": "hivetty notify --from-hook claude", "timeout": 10 }] }],
    "PermissionRequest": [{ "matcher": "", "hooks": [{ "type": "command", "command": "hivetty notify --from-hook claude", "timeout": 86400 }] }]
  }
}
```

`Notification` and `Stop` raise the alert. `SessionStart` and `UserPromptSubmit` only keep the
status board's working / idle state accurate. `PermissionRequest` waits for your click in Hivetty,
which is why its timeout is long. Claude Code's own prompt stays usable meanwhile: answer in
whichever place you like. Without this hook, Hivetty shows that Claude Code is waiting but you
answer in the terminal.

Any other tool, script or CI job can raise the same alert with a plain notification:

```powershell
npm run build; hivetty notify --title Build "finished with exit code $LASTEXITCODE"
```

## CLI overview

`hivetty` controls the running app from any shell, script or agent. Inside a Hivetty terminal it is
always on `PATH`. The installer also adds it to the system `PATH` for other terminals. Commands act
on the pane they run in unless you pass `--pane <id>` (ids come from `hivetty ls`), and `--json`
prints machine-readable output.

```powershell
hivetty ls                                      # workspaces, tabs and panes, with ids
hivetty new --name api --cwd C:\src\api -- claude
hivetty split right -- npm run dev              # split this pane and run a command
hivetty split down --url http://localhost:3000  # open a browser pane instead
hivetty send --pane <id> -- npm test -- --watch # type into a pane (put text after --)
hivetty read --pane <id> --scrollback 200       # print what a pane shows
hivetty jump                                    # go to the latest unread notification
hivetty template apply "Agent + dev" C:\src\api # lay out a saved template in a folder
```

| Area | Commands |
| --- | --- |
| Workspaces and panes | `list` (`ls`), `new-workspace` (`new`), `new-tab`, `split`, `focus`, `close`, `select`, `rename`, `identify` |
| Talking to panes | `send`, `read`, `notify`, `jump` |
| Agents | `hooks setup \| status \| remove`, `notify --from-hook <agent>` |
| Templates and project commands | `template list \| apply`, `commands`, `run <name>` |
| Files and media | `open <path>` (images, video and audio in a media pane, folders as workspaces, other files in your editor), `record start \| stop \| list` |
| Remote machines | `ssh <host> [--cwd <dir>]`, `upload <files>` |
| Browser panes | `browser open \| navigate \| snapshot \| click \| fill \| type \| press \| eval \| text \| screenshot \| wait \| console \| network \| profiles \| import` |
| Session host | `host status \| list \| kill \| stop`, `save-session` |
| Settings and updates | `config path \| get \| set \| unset \| reload`, `update`, `state`, `ping` |
| Shell completions | `completion powershell \| bash \| zsh \| fish \| elvish` |

Driving a browser pane works the way agent browser tools do: take a snapshot to get element refs,
then act on them.

```powershell
hivetty browser open http://localhost:3000
hivetty browser snapshot -i       # interactive elements, labelled e1, e2, ...
hivetty browser fill e3 "hello@example.com"
hivetty browser click e5
hivetty browser screenshot page.png
```

To get tab completion in PowerShell, add this line to your `$PROFILE`:

```powershell
hivetty completion powershell | Out-String | Invoke-Expression
```

Run `hivetty --help` (or `hivetty <command> --help`) for every option.

### What programs may do

Each pane gets its own identity (`HIVETTY_TOKEN`, checked against the process that is calling), and
the CLI is limited by it:

- **Freely:** list things, send notifications, create workspaces, and type into, read, split or
  close panes in the caller's own workspace and in workspaces it created.
- **After a click in the Hivetty window:** the same in any other workspace (allow it once, or until
  the calling pane closes), and everything from a program outside Hivetty (once, or for 10 minutes).
- **After a click every time:** change a setting, import cookies or history, install an update,
  stop the session host, or type into a pane whose agent is asking for permission.
- **Never:** answer a permission prompt. Only the window and the notification can.

This keeps agents and scripts from interfering with each other or approving their own requests. It
isn't a sandbox: a program running as you can still edit your files, including Hivetty's own config.

**tmux shim.** Inside Hivetty a `tmux.exe` that speaks enough of tmux's CLI is also on `PATH`, so
tools that drive tmux (such as Claude Code agent teams) get real Hivetty splits.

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
.\scripts\test.ps1   # everything CI checks: UI types, build and tests, Rust tests
```

## Reporting a problem

Settings → Updates → **Copy diagnostics** puts versions, the latest crash and the end of the log on
the clipboard, with secret-looking values masked. The files are in `%APPDATA%\Hivetty\logs`.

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
