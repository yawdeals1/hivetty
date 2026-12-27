// Mirrors hivetty-core model types (serde JSON).
export type Id = string;
export type Axis = "row" | "column";
export type Dir = "left" | "right" | "up" | "down";

export type LayoutNode =
  | { type: "leaf"; pane: Id }
  | { type: "split"; axis: Axis; ratio: number; a: LayoutNode; b: LayoutNode };

export type PaneKind =
  | { type: "terminal"; profile: string; cwd?: string; command?: string }
  | { type: "browser"; url: string }
  | { type: "media"; path: string }
  | { type: "diff"; root: string };

export type AgentState = "working" | "waiting" | "finished" | "idle";

/** What the coding agent in a pane is doing (from its hooks). */
export interface AgentStatus {
  agent: string;
  state: AgentState;
  /** unix ms when this state began */
  since: number;
  message?: string;
  /** While waiting: id of the prompt, when buttons can answer it with keystrokes. */
  prompt?: string;
}

/** A permission an agent asks for through its hook; answering names this id. */
export interface ToolRequest {
  id: Id;
  tool: string;
  target?: string;
  kind: "command" | "diff" | "text";
  text: string;
  truncated?: boolean;
  note?: string;
  fields?: [string, string][];
  /** what "Always" grants, in words; absent when not offered */
  always?: string;
}

/** Something a program asked for over the pipe that needs a click. */
export interface AccessRequest {
  id: Id;
  who: string;
  action: string;
  detail: string | null;
  remember: string | null;
}

export interface WorktreeInfo {
  repo: string;
  path: string;
  branch: string;
  base?: string;
  agent?: string;
}

export interface Tokens {
  input: number;
  output: number;
  cache_write: number;
  cache_read: number;
  cost: number;
  unpriced: boolean;
  messages: number;
}

export interface RateLimit {
  label: string;
  used_percent: number;
  window_minutes: number | null;
  resets_at: number | null;
}

export interface AccountUsage {
  tool: AccountTool;
  id: string;
  name: string;
  block: Tokens;
  block_resets: number | null;
  today: Tokens;
  week: Tokens;
  limits: RateLimit[];
  /** Out of its plan limit until then (routing moved work elsewhere). */
  limited_until: number | null;
  /** Name of the account used instead meanwhile. */
  routed_to: string | null;
}

export interface DayUsage {
  date: string;
  start: number;
  /** "tool:id" -> totals that day */
  accounts: Record<string, Tokens>;
}

export interface HistoryAccount {
  key: string;
  tool: AccountTool;
  id: string;
  name: string;
}

export interface UsageHistory {
  days: DayUsage[];
  accounts: HistoryAccount[];
  at: number;
}

export interface RoutingLimit {
  tool: AccountTool;
  id: string;
  name: string;
  until: number;
  kind: string;
  routed_to: string | null;
}

export interface RoutingStatus {
  enabled: boolean;
  limits: RoutingLimit[];
  moved: number;
}

export interface UsageSummary {
  panes: Record<Id, Tokens>;
  accounts: AccountUsage[];
  at: number;
}

export interface DiffHunk {
  header: string;
  old_start: number;
  new_start: number;
  lines: string[];
}

export interface FileDiff {
  path: string;
  old_path?: string;
  status: "modified" | "added" | "deleted" | "renamed" | "untracked";
  binary: boolean;
  additions: number;
  deletions: number;
  hunks: DiffHunk[];
}

export interface RepoDiff {
  root: string;
  branch: string;
  sig: string;
  unstaged: FileDiff[];
  staged: FileDiff[];
  untracked: FileDiff[];
}

export interface Loc {
  root: string;
  total: number;
  files: number;
  languages: [string, number, number][];
}

export interface WorktreeSuggestion {
  repo: string;
  name: string;
  branch: string;
  base: string;
  branches: string[];
}

export interface WorktreeState {
  path: string;
  branch: string;
  exists: boolean;
  changed: number;
  commits: number;
  merged: boolean;
  main_branch: string;
}

export interface Pane {
  id: Id;
  kind: PaneKind;
  title: string | null;
  cwd: string | null;
  /** cwd as a Windows path (WSL translated; absent for ssh panes) */
  local_cwd?: string;
  unread: boolean;
  running: boolean;
  last_exit: number | null;
  exited: boolean;
  agent?: { agent: string; session_id: string };
  git?: GitInfo;
  ports?: number[];
  /** Restored with a recorded agent session that can be resumed. */
  resumable?: boolean;
  status?: AgentStatus;
  /** permissions being asked for right now, oldest first */
  requests?: ToolRequest[];
}

export interface PrInfo {
  number: number;
  title: string;
  url: string;
  state: "OPEN" | "CLOSED" | "MERGED" | string;
  draft: boolean;
  checks: "passing" | "failing" | "pending" | "none" | string;
}

export interface GitInfo {
  root: string;
  branch: string;
  detached: boolean;
  dirty: boolean;
  pr?: PrInfo;
}

export interface Surface {
  id: Id;
  title: string | null;
  root: LayoutNode;
  focused: Id;
  zoomed: Id | null;
}

export interface Workspace {
  id: Id;
  name: string;
  description: string | null;
  color: string | null;
  surfaces: Surface[];
  active_surface: Id;
  /** set for workspaces opened with `hivetty ssh` */
  remote?: Remote;
  /** folder opened with "Open folder…" (file explorer root) */
  folder?: string;
  /** account id per tool ("claude" | "codex") for new terminals; "default" = the tool's own login */
  accounts?: Record<string, string>;
  /** agent workspace on its own git worktree */
  worktree?: WorktreeInfo;
  /** notifications here never chime or toast */
  muted?: boolean;
}

export type AccountTool = "claude" | "codex";

export interface Account {
  id: string;
  name: string;
  dir?: string;
}

export interface AccountStatus {
  tool: AccountTool;
  id: string;
  name: string;
  dir: string;
  signed_in: boolean;
  who: string | null;
  is_default: boolean;
  managed: boolean;
}

export interface FsEntry {
  name: string;
  path: string;
  dir: boolean;
  size: number;
  mtime: number;
  hidden: boolean;
}

/** An image in a Claude Code session's transcript (src-tauri/src/agent_images.rs). */
export interface AgentImage {
  index: number;
  source: "pasted" | "tool";
  label: string;
  media_type: string;
  timestamp: string | null;
  size: number;
}

export interface FsStat {
  exists: boolean;
  dir: boolean;
  size: number;
  mtime: number;
}

export interface Remote {
  host: string;
  port?: number;
  identity?: string;
  options?: string[];
}

export interface HostStatus {
  running: boolean;
  sessions: number;
  live: number;
  exe: string | null;
}

export interface PaneStatus {
  text: string;
  kind: "busy" | "done" | "error";
}

export interface Notification {
  id: Id;
  pane: Id;
  workspace: Id;
  title: string | null;
  body: string;
  ts: number;
  read: boolean;
}

export interface Model {
  workspaces: Workspace[];
  active_workspace: Id | null;
  panes: Record<Id, Pane>;
  notifications: Notification[];
}

export interface Profile {
  id: string;
  name: string;
  command: string;
  args: string[];
  shell: string;
}

export interface Info {
  profiles: Profile[];
  default_profile: string;
  pipe: string;
  version: string;
  debug_perf: boolean;
  /** which ConPTY new local terminals use */
  conpty: "bundled" | "inbox";
}

export interface Theme {
  name: string;
  background: string;
  foreground: string;
  cursor?: string;
  selection_background?: string;
  black: string;
  red: string;
  green: string;
  yellow: string;
  blue: string;
  magenta: string;
  cyan: string;
  white: string;
  bright_black: string;
  bright_red: string;
  bright_green: string;
  bright_yellow: string;
  bright_blue: string;
  bright_magenta: string;
  bright_cyan: string;
  bright_white: string;
}

export type CommandTarget = "current" | "split-right" | "split-down" | "tab" | "workspace";

export interface CustomCommand {
  name: string;
  command: string;
  target: CommandTarget;
  cwd?: string | null;
  profile?: string | null;
  description?: string | null;
  keybinding?: string | null;
  /** project file it came from; null = user settings */
  source?: string | null;
}

export interface Prompt {
  name: string;
  text: string;
  description?: string | null;
  submit?: boolean;
  keybinding?: string | null;
  /** project file it came from; null = user settings */
  source?: string | null;
}

export interface Config {
  font: { family: string; size: number; line_height: number };
  cursor: { style: "bar" | "block" | "underline"; blink: boolean };
  theme: string;
  themes: Theme[];
  /** interface theme name, or "match" to follow the terminal theme */
  ui_theme: string;
  /** use light_theme / light_ui_theme while Windows is in light mode */
  follow_os_theme?: boolean;
  light_theme?: string;
  light_ui_theme?: string;
  notifications?: NotificationsConfig;
  templates?: WorkspaceTemplate[];
  terminal: { scrollback: number; copy_on_select: boolean; confirm_multiline_paste: boolean; bell: "attention" | "sound" | "none"; attention_sound: boolean; tmux_shim: boolean; agent_hooks: boolean; wsl_shell_integration: boolean; screen_reader: boolean; inline_images: boolean; bundled_conpty: boolean };
  default_profile?: string;
  profiles: { id: string; name: string; command: string; args: string[]; shell?: string; cwd?: string; env?: Record<string, string> }[];
  hidden_profiles: string[];
  keybindings: Record<string, string | null>;
  session: { restore: boolean; scrollback: boolean; scrollback_lines: number; resume_agents: boolean; persistent: boolean };
  editor?: { command: string; terminal: boolean };
  commands: CustomCommand[];
  prompts: Prompt[];
  window: { global_hotkey?: string; hotkey_minimizes: boolean };
  updates: { channel: "stable" | "nightly"; check: boolean; endpoint?: string };
  accounts: {
    claude: Account[];
    codex: Account[];
    default_claude?: string;
    default_codex?: string;
    routing: { enabled: boolean; move_sessions: boolean; move_back: boolean; resume_prompt: string };
  };
}

export interface NotifyEvents {
  agent_finished: boolean;
  agent_waiting: boolean;
  other: boolean;
}

export interface NotificationsConfig {
  chime: NotifyEvents;
  toast: NotifyEvents;
  quiet_hours: { enabled: boolean; start: string; end: string };
}

export type TemplateNode =
  | { type: "split"; axis: Axis; ratio?: number; a: TemplateNode; b: TemplateNode }
  | { type: "terminal"; profile?: string | null; cwd?: string | null; command?: string | null }
  | { type: "browser"; url: string }
  | { type: "diff" };

export interface WorkspaceTemplate {
  name: string;
  description?: string | null;
  tabs: { title?: string | null; layout: TemplateNode }[];
}

/** template_capture: the template plus the pane behind each terminal/browser leaf */
export interface CapturedTemplate {
  template: WorkspaceTemplate;
  panes: Id[];
  base: string | null;
}

export interface OnboardingAgent {
  id: string;
  label: string;
  found: boolean;
  installed: boolean;
  file: string;
}

export interface OnboardingStatus {
  first_run: boolean;
  agents: OnboardingAgent[];
  cli: string | null;
  bin_dir: string | null;
  on_path: boolean;
  dev: boolean;
}

export interface UpdateStatus {
  state: "unconfigured" | "idle" | "checking" | "none" | "available" | "downloading" | "installing" | "error";
  channel: string;
  current: string;
  version: string | null;
  notes: string | null;
  date: string | null;
  error: string | null;
}

export interface ConfigState {
  config: Config;
  warnings: string[];
  error: string | null;
  path: string;
  builtin_themes: Theme[];
}

export interface BrowserProfile {
  id: string;
  browser: string;
  name: string;
}

export interface ImportReport {
  profile: string;
  browser: string;
  history?: { imported?: number; error?: string };
  cookies?: { imported?: number; app_bound?: number; failed?: number; applied?: boolean; error?: string };
}

export interface FindOpts {
  root: string;
  query: string;
  regex: boolean;
  case_sensitive: boolean;
  whole_word: boolean;
  include: string;
  all_files: boolean;
}

export interface FindHit {
  line: number;
  col: number;
  len: number;
  text: string;
}

export interface FileHits {
  path: string;
  rel: string;
  hits: FindHit[];
}

export type FindMessage =
  | { id: number; files: FileHits[]; done?: undefined }
  | { id: number; done: true; files_searched?: number; matches?: number; truncated?: boolean; error?: string };
