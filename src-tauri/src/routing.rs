//! Account routing: when a Claude Code or Codex account runs out of its plan limit, work moves
//! to another signed-in account until the limit resets, then everything goes back.
//!
//! - Detection reads the agents' own logs (`usage.rs`): Claude writes a synthetic
//!   `usage_limit_reached` message with the reset time, Codex reports a window at 100%.
//! - While an account is limited, `route` sends every workspace that would use it to the next
//!   signed-in account (`AccountsConfig::fallback_order`). The workspaces' account files are
//!   rewritten, so new terminals and the next command in open ones pick it up.
//! - The session that hit the limit is moved: its transcript is copied to the other account's
//!   folder, the agent is stopped and `claude --resume <id>` (or `codex resume <id>`) is typed
//!   into the same shell, which now points at the other account.
//! - When the reset time passes the limit is dropped, workspaces go back to their accounts, and
//!   moved sessions are moved back once they sit idle.
//!
//! A transcript can be copied (a moved session) or forked into another account's folder, old
//! limit message included. So every hit is claimed once, by the account it happened on
//! (`State::claim`); the same hit seen under another account is a copy and says nothing about it.
//!
//! State is kept in `<data>/routing.json`, so a restart remembers limits and moved sessions.

use crate::app::{emit_state, now_ms, AppState};
use crate::usage::LimitHit;
use hivetty_core::config::ACCOUNT_TOOLS;
use hivetty_core::layout::PaneId;
use hivetty_core::model::{AgentState, WorkspaceId};
use parking_lot::Mutex;
use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::atomic::Ordering;
use std::sync::OnceLock;
use std::time::Duration;
use tauri::{AppHandle, Manager};

const MINUTE: u64 = 60_000;
/// A limit hit older than this when first seen is history, not news.
const FRESH: u64 = 30 * MINUTE;
/// How far back the first scan looks for limits still in force.
const LOOK_BACK: u64 = 7 * 86_400_000;
/// Claimed hits are remembered longer than any limit lasts.
const KEEP_HITS: u64 = 8 * 86_400_000;
/// How long a moved session must sit idle before it is moved back.
const IDLE_BEFORE_MOVE_BACK: u64 = 2 * MINUTE;

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
pub struct Limit {
    pub tool: String,
    pub id: String,
    /// When the limit resets (unix millis).
    pub until: u64,
    pub kind: String,
    /// When it was hit.
    pub hit_at: u64,
}

#[derive(Serialize, Deserialize, Clone, Debug)]
struct Moved {
    pane: PaneId,
    tool: String,
    /// The account the session was moved away from (and goes back to).
    from: String,
    to: String,
    at: u64,
}

/// A limit hit and the account it happened on. Copies of a transcript keep the timestamp
/// (milliseconds), so it identifies the hit.
#[derive(Serialize, Deserialize, Clone, Debug)]
struct Claimed {
    tool: String,
    id: String,
    ts: u64,
}

#[derive(Debug, PartialEq)]
enum Claim {
    /// Not seen before: now belongs to this account.
    New,
    /// Already known for this account.
    Known,
    /// Another account's hit, in a copied or forked transcript.
    Copy,
}

#[derive(Serialize, Deserialize, Default)]
struct State {
    limits: Vec<Limit>,
    #[serde(default)]
    hits: Vec<Claimed>,
    moved: Vec<Moved>,
    /// Agent session id -> timestamp of the newest limit hit already acted on.
    handled: HashMap<String, u64>,
    /// Panes being moved right now.
    #[serde(skip)]
    busy: Vec<PaneId>,
}

impl State {
    fn claim(&mut self, tool: &str, id: &str, ts: u64) -> Claim {
        match self.hits.iter().find(|h| h.tool == tool && h.ts == ts) {
            Some(h) if h.id == id => Claim::Known,
            Some(_) => Claim::Copy,
            None => {
                self.hits.push(Claimed { tool: tool.into(), id: id.into(), ts });
                Claim::New
            }
        }
    }

    /// Repair state saved before hits were claimed: one hit could mark two accounts. The first
    /// one recorded is where it happened; the others only held a copy.
    fn repaired(mut self) -> Self {
        for l in std::mem::take(&mut self.limits) {
            if self.claim(&l.tool, &l.id, l.hit_at) != Claim::Copy {
                self.limits.push(l);
            }
        }
        self
    }
}

fn state_file() -> PathBuf {
    crate::config::data_dir().join("routing.json")
}

fn state() -> &'static Mutex<State> {
    static S: OnceLock<Mutex<State>> = OnceLock::new();
    S.get_or_init(|| Mutex::new(std::fs::read_to_string(state_file()).ok().and_then(|t| serde_json::from_str::<State>(&t).ok()).unwrap_or_default().repaired()))
}

fn save(s: &State) {
    if let Ok(text) = serde_json::to_string_pretty(s) {
        let _ = crate::config::write_atomic(&state_file(), text.as_bytes());
    }
}

fn enabled(app: &AppHandle) -> bool {
    app.state::<AppState>().config.lock().config.accounts.routing.enabled
}

fn is_limited(s: &State, tool: &str, id: &str, now: u64) -> bool {
    s.limits.iter().any(|l| l.tool == tool && l.id == id && l.until > now)
}

/// The account to use for `tool` when `preferred` is the one asked for: `preferred` itself,
/// unless it is out of its limit and another signed-in account isn't.
pub fn route(app: &AppHandle, tool: &str, preferred: &str) -> String {
    let now = now_ms();
    if !enabled(app) || !is_limited(&state().lock(), tool, preferred, now) {
        return preferred.to_string();
    }
    let order = app.state::<AppState>().config.lock().config.accounts.fallback_order(tool);
    let free: Vec<String> = {
        let s = state().lock();
        order.into_iter().filter(|id| id != preferred && !is_limited(&s, tool, id, now)).collect()
    };
    free.into_iter().find(|id| crate::accounts::signed_in(app, tool, id)).unwrap_or_else(|| preferred.to_string())
}

/// When `tool`/`id` is limited: until when, and the account work goes to meanwhile.
pub fn limited(app: &AppHandle, tool: &str, id: &str) -> Option<(u64, Option<String>)> {
    let until = state().lock().limits.iter().find(|l| l.tool == tool && l.id == id && l.until > now_ms()).map(|l| l.until)?;
    let to = Some(route(app, tool, id)).filter(|t| t != id).map(|t| crate::accounts::name_of(app, tool, &t));
    Some((until, to))
}

#[derive(Serialize)]
pub struct Status {
    pub enabled: bool,
    pub limits: Vec<LimitView>,
    /// Sessions running on another account right now.
    pub moved: usize,
}

#[derive(Serialize)]
pub struct LimitView {
    pub tool: String,
    pub id: String,
    pub name: String,
    pub until: u64,
    pub kind: String,
    /// Name of the account used instead (None: no other account is free).
    pub routed_to: Option<String>,
}

pub fn status(app: &AppHandle) -> Status {
    let now = now_ms();
    let (limits, moved) = {
        let s = state().lock();
        (s.limits.iter().filter(|l| l.until > now).cloned().collect::<Vec<_>>(), s.moved.len())
    };
    let limits = limits
        .into_iter()
        .map(|l| {
            let to = Some(route(app, &l.tool, &l.id)).filter(|t| *t != l.id).map(|t| crate::accounts::name_of(app, &l.tool, &t));
            LimitView { name: crate::accounts::name_of(app, &l.tool, &l.id), tool: l.tool, id: l.id, until: l.until, kind: l.kind, routed_to: to }
        })
        .collect();
    Status { enabled: enabled(app), limits, moved }
}

/// The user says the account is fine again: drop its limit now (moved sessions go back once idle).
pub fn clear(app: &AppHandle, tool: &str, id: &str) {
    {
        let mut s = state().lock();
        s.limits.retain(|l| !(l.tool == tool && l.id == id));
        save(&s);
    }
    changed(app);
}

/// Routing changed: rewrite the workspaces' account files and refresh what the UI shows.
fn changed(app: &AppHandle) {
    crate::accounts::sync_env_files(app, false);
    crate::usage::invalidate();
    use tauri::Emitter;
    let _ = app.emit("routing-changed", ());
}

/// Record a limit hit for an account.
fn mark_limited(tool: &str, id: &str, hit: &LimitHit) {
    let mut s = state().lock();
    let now = now_ms();
    s.limits.retain(|l| l.until > now);
    if let Some(l) = s.limits.iter_mut().find(|l| l.tool == tool && l.id == id) {
        if hit.until > l.until {
            l.until = hit.until;
            l.kind = hit.kind.clone();
        }
    } else {
        s.limits.push(Limit { tool: tool.into(), id: id.into(), until: hit.until, kind: hit.kind.clone(), hit_at: hit.ts });
    }
    save(&s);
}

/// "4:50 PM" (today) or "Mon 4:50 PM" (another day), local time.
fn fmt_time(ms: u64) -> String {
    use windows_sys::Win32::System::Time::{GetTimeZoneInformation, TIME_ZONE_INFORMATION};
    let mut tz: TIME_ZONE_INFORMATION = unsafe { std::mem::zeroed() };
    let r = unsafe { GetTimeZoneInformation(&mut tz) };
    let bias = tz.Bias + if r == 2 { tz.DaylightBias } else { tz.StandardBias };
    let local = |t: u64| t as i64 - bias as i64 * MINUTE as i64;
    let day = |t: i64| t.div_euclid(86_400_000);
    let t = local(ms);
    let mins = t.rem_euclid(86_400_000) / MINUTE as i64;
    let (h, m) = (mins / 60, mins % 60);
    let h12 = if h % 12 == 0 { 12 } else { h % 12 };
    let ampm = if h < 12 { "AM" } else { "PM" };
    let clock = format!("{h12}:{m:02} {ampm}");
    if day(t) == day(local(now_ms())) {
        clock
    } else {
        // 1970-01-01 was a Thursday
        let wd = ["Thu", "Fri", "Sat", "Sun", "Mon", "Tue", "Wed"][day(t).rem_euclid(7) as usize];
        format!("{wd} {clock}")
    }
}

fn kind_label(kind: &str) -> &str {
    match kind {
        "five_hour" | "5h" => "5-hour",
        "seven_day" | "weekly" => "weekly",
        "seven_day_opus" => "weekly Opus",
        "seven_day_sonnet" => "weekly Sonnet",
        _ => "usage",
    }
}

// ---- the watcher ----

pub fn start(app: AppHandle) {
    std::thread::Builder::new()
        .name("account-routing".into())
        .spawn(move || {
            crate::app::wait_restored();
            // apply limits remembered from the last run (or drop the expired ones)
            changed(&app);
            let mut n: u64 = 0;
            loop {
                // first a look back over a whole week (limits hit while Hivetty was closed),
                // then once a minute at what was just written
                let scan = if n == 0 { Some(LOOK_BACK) } else { n.is_multiple_of(6).then_some(FRESH) };
                tick(&app, scan);
                n += 1;
                std::thread::sleep(Duration::from_secs(10));
            }
        })
        .ok();
}

fn tick(app: &AppHandle, scan: Option<u64>) {
    let now = now_ms();
    // 1. limits that reset
    let expired = {
        let mut s = state().lock();
        let before = s.limits.len();
        s.limits.retain(|l| l.until > now);
        s.handled.retain(|_, ts| now.saturating_sub(*ts) < 2 * 86_400_000);
        s.hits.retain(|h| now.saturating_sub(h.ts) < KEEP_HITS);
        let gone = before != s.limits.len();
        if gone {
            save(&s);
        }
        gone
    };
    if expired {
        changed(app);
    }
    let routing = app.state::<AppState>().config.lock().config.accounts.routing.clone();
    if !routing.enabled {
        return;
    }
    let dirs = crate::accounts::account_dirs(app);
    // 2. agent sessions in panes that just hit a limit
    let sessions: Vec<(PaneId, String, String)> = {
        let st = app.state::<AppState>();
        let m = st.model.lock();
        m.panes.values().filter_map(|p| p.agent.as_ref().filter(|a| ACCOUNT_TOOLS.contains(&a.agent.as_str())).map(|a| (p.id, a.agent.clone(), a.session_id.clone()))).collect()
    };
    for (pane, agent, session) in sessions {
        let Some(loc) = crate::usage::session_location(&dirs, &agent, &session) else { continue };
        let Some(hit) = loc.limit else { continue };
        if hit.until <= now || now.saturating_sub(hit.ts) > FRESH {
            continue;
        }
        let (tool, id) = (dirs[loc.account].0.clone(), dirs[loc.account].1.clone());
        let claim = {
            let mut s = state().lock();
            if s.handled.get(&session).is_some_and(|t| *t >= hit.ts) {
                continue;
            }
            s.handled.insert(session.clone(), hit.ts);
            let claim = s.claim(&tool, &id, hit.ts);
            save(&s);
            claim
        };
        match claim {
            Claim::Copy => continue,
            Claim::New => mark_limited(&tool, &id, &hit),
            Claim::Known => {}
        }
        changed(app);
        let target = resolved_for_pane(app, pane, &tool);
        let from_name = crate::accounts::name_of(app, &tool, &id);
        let label = crate::accounts::label(&tool);
        if target == id || is_limited(&state().lock(), &tool, &target, now) {
            crate::app::deliver_notification(
                app,
                pane,
                Some(format!("{label} limit reached")),
                format!("{from_name} hit its {} limit (resets {}). No other signed-in account is free to take over.", kind_label(&hit.kind), fmt_time(hit.until)),
            );
            continue;
        }
        let to_name = crate::accounts::name_of(app, &tool, &target);
        let body = if routing.move_sessions {
            spawn_move(app, pane, &agent, &session, true);
            format!("{from_name} hit its {} limit. Moving this session to {to_name}; new sessions use {to_name} until {}.", kind_label(&hit.kind), fmt_time(hit.until))
        } else {
            format!("{from_name} hit its {} limit. New sessions use {to_name} until {}.", kind_label(&hit.kind), fmt_time(hit.until))
        };
        crate::app::deliver_notification(app, pane, Some(format!("{label}: switched to {to_name}")), body);
    }
    // 3. limits hit anywhere else: outside Hivetty's panes, or while it was closed
    if let Some(back) = scan {
        let mut found: Vec<(String, String, LimitHit)> = Vec::new();
        for (tool, id, _, dir) in &dirs {
            found.extend(crate::usage::account_limits(tool, dir, now.saturating_sub(back)).into_iter().filter(|h| h.until > now).map(|h| (tool.clone(), id.clone(), h)));
        }
        // originals claim their hit before forks of them do
        found.sort_by_key(|(_, _, h)| (h.forked, h.ts));
        for (tool, id, hit) in found {
            let was_limited = {
                let mut s = state().lock();
                if s.claim(&tool, &id, hit.ts) != Claim::New {
                    continue;
                }
                is_limited(&s, &tool, &id, now)
            };
            mark_limited(&tool, &id, &hit);
            changed(app);
            if !was_limited {
                notify_rerouted(app, &tool, &id, &hit);
            }
        }
    }
    // 4. moved sessions whose account is back
    if routing.move_back {
        move_back(app, now);
    }
}

/// Say that new sessions go to another account (nothing to say when none is free).
fn notify_rerouted(app: &AppHandle, tool: &str, id: &str, hit: &LimitHit) {
    let to = route(app, tool, id);
    let Some(pane) = app.state::<AppState>().model.lock().focused_pane().filter(|_| to != id) else { return };
    let (from, to) = (crate::accounts::name_of(app, tool, id), crate::accounts::name_of(app, tool, &to));
    crate::app::deliver_notification(
        app,
        pane,
        Some(format!("{}: switched to {to}", crate::accounts::label(tool))),
        format!("{from} hit its {} limit. New sessions use {to} until {}.", kind_label(&hit.kind), fmt_time(hit.until)),
    );
}

/// The account a pane's workspace resolves to for `tool` right now.
fn resolved_for_pane(app: &AppHandle, pane: PaneId, tool: &str) -> String {
    let ws = workspace_of(app, pane);
    crate::accounts::resolved(app, ws, tool)
}

fn workspace_of(app: &AppHandle, pane: PaneId) -> Option<WorkspaceId> {
    let st = app.state::<AppState>();
    let m = st.model.lock();
    m.workspaces.iter().find(|w| w.surfaces.iter().any(|s| s.root.contains(pane))).map(|w| w.id)
}

fn move_back(app: &AppHandle, now: u64) {
    let moved: Vec<Moved> = state().lock().moved.clone();
    for mv in moved {
        if is_limited(&state().lock(), &mv.tool, &mv.from, now) {
            continue;
        }
        let st = app.state::<AppState>();
        let (exists, agent, idle_for, visible) = {
            let m = st.model.lock();
            match m.panes.get(&mv.pane) {
                Some(p) => {
                    let idle_for = p.status.as_ref().filter(|s| s.state == AgentState::Finished).map(|s| now.saturating_sub(s.since));
                    let visible = st.focused.load(Ordering::Relaxed) && m.focused_pane() == Some(mv.pane);
                    (true, p.agent.clone().filter(|_| p.running), idle_for, visible)
                }
                None => (false, None, None, false),
            }
        };
        let Some(agent) = agent.filter(|_| exists) else {
            // the pane closed or the agent exited: its next start already uses the right account
            forget_moved(mv.pane);
            continue;
        };
        if resolved_for_pane(app, mv.pane, &mv.tool) == mv.to {
            continue; // still where it should be (e.g. the workspace now picks that account)
        }
        // only a session waiting for its next prompt, that the user isn't looking at
        if idle_for.is_some_and(|t| t >= IDLE_BEFORE_MOVE_BACK) && !visible {
            spawn_move(app, mv.pane, &agent.agent, &agent.session_id, false);
        }
    }
}

fn forget_moved(pane: PaneId) {
    let mut s = state().lock();
    let before = s.moved.len();
    s.moved.retain(|m| m.pane != pane);
    if s.moved.len() != before {
        save(&s);
    }
}

// ---- moving a session ----

fn spawn_move(app: &AppHandle, pane: PaneId, agent: &str, session: &str, carry_on: bool) {
    {
        let mut s = state().lock();
        if s.busy.contains(&pane) {
            return;
        }
        s.busy.push(pane);
    }
    let (app, agent, session) = (app.clone(), agent.to_string(), session.to_string());
    std::thread::Builder::new()
        .name("account-move".into())
        .spawn(move || {
            let r = move_session(&app, pane, &agent, &session, carry_on);
            state().lock().busy.retain(|p| *p != pane);
            if let Err(e) = r {
                hivetty_core::logln!("hivetty: moving {agent} session {session}: {e:#}");
                let cmd = crate::session::resume_command(&agent, &session).unwrap_or_default();
                crate::app::deliver_notification(
                    &app,
                    pane,
                    Some("Couldn't move the session".into()),
                    format!("{e}. New sessions already use the other account; to continue this one there, exit the agent and run `{cmd}`."),
                );
            }
        })
        .ok();
}

/// Move a pane's agent session to the account its workspace resolves to now.
/// `carry_on`: send the resume prompt (the session stopped mid-turn at the limit).
fn move_session(app: &AppHandle, pane: PaneId, agent: &str, session: &str, carry_on: bool) -> anyhow::Result<()> {
    let st = app.state::<AppState>();
    let dirs = crate::accounts::account_dirs(app);
    let loc = crate::usage::session_location(&dirs, agent, session).ok_or_else(|| anyhow::anyhow!("its transcript wasn't found"))?;
    let (tool, from) = (dirs[loc.account].0.clone(), dirs[loc.account].1.clone());
    let to = resolved_for_pane(app, pane, &tool);
    if to == from {
        forget_moved(pane);
        return Ok(());
    }
    let from_dir = dirs[loc.account].3.clone();
    let to_dir = crate::accounts::dir_of_id(app, &tool, &to).ok_or_else(|| anyhow::anyhow!("account {to} is gone"))?;
    let resume = crate::session::resume_command(agent, session).ok_or_else(|| anyhow::anyhow!("can't resume {agent} sessions"))?;
    if !st.model.lock().panes.get(&pane).is_some_and(|p| p.running) {
        anyhow::bail!("this terminal doesn't report when the agent exits (shell integration is off)");
    }

    copy_session(&tool, session, &loc.files, &from_dir, &to_dir)?;

    // Stop the agent: Esc cancels Claude's "continuing automatically at ..." wait (and any
    // open prompt), Ctrl+C twice exits. Repeat once in case the first Ctrl+C only cleared input.
    let running = || st.model.lock().panes.get(&pane).is_some_and(|p| p.running);
    let mut exited = false;
    for _ in 0..2 {
        for (keys, wait) in [("\x1b", 600), ("\x03", 400), ("\x03", 0)] {
            if !st.ptys.write(pane, keys.as_bytes()) {
                anyhow::bail!("the terminal closed");
            }
            std::thread::sleep(Duration::from_millis(wait));
        }
        for _ in 0..40 {
            std::thread::sleep(Duration::from_millis(250));
            if !running() {
                exited = true;
                break;
            }
        }
        if exited {
            break;
        }
    }
    if !exited {
        anyhow::bail!("the agent didn't exit");
    }
    // let the prompt draw (and the shell re-read its account file) before typing
    std::thread::sleep(Duration::from_millis(700));
    let prompt = app.state::<AppState>().config.lock().config.accounts.routing.resume_prompt.clone();
    let prompt: String = prompt.chars().filter(|c| !matches!(c, '"' | '`' | '$' | '\'' | '\r' | '\n' | '%' | '^' | '&' | '|' | '<' | '>' | ';')).collect();
    let cmd = if carry_on && !prompt.trim().is_empty() { format!("{resume} \"{}\"", prompt.trim()) } else { resume };
    if !st.ptys.write(pane, format!("{cmd}\r").as_bytes()) {
        anyhow::bail!("the terminal closed");
    }
    {
        let mut s = state().lock();
        // moving back to where it started ends the record; a move away starts (or keeps) one
        let original = s.moved.iter().find(|m| m.pane == pane).map(|m| m.from.clone()).unwrap_or_else(|| from.clone());
        s.moved.retain(|m| m.pane != pane);
        if original != to {
            s.moved.push(Moved { pane, tool: tool.clone(), from: original, to: to.clone(), at: now_ms() });
        }
        save(&s);
    }
    if !carry_on {
        let label = crate::accounts::label(&tool);
        let body = format!("{} is available again; this session is back on it.", crate::accounts::name_of(app, &tool, &to));
        crate::app::deliver_notification(app, pane, Some(format!("{label}: back on {}", crate::accounts::name_of(app, &tool, &to))), body);
    }
    emit_state(app);
    Ok(())
}

/// Copy a session's transcript (and what belongs with it) from one account folder to another,
/// at the same place relative to the folder, so `--resume <id>` finds it there.
fn copy_session(tool: &str, session: &str, files: &[PathBuf], from_dir: &Path, to_dir: &Path) -> anyhow::Result<()> {
    let main = files.first().ok_or_else(|| anyhow::anyhow!("no transcript"))?;
    let rel = main.strip_prefix(from_dir).map_err(|_| anyhow::anyhow!("transcript outside its account folder"))?;
    copy_jsonl(main, &to_dir.join(rel))?;
    if tool == "claude" {
        // <project>/<session>/ holds subagent transcripts and tool results
        if let Some(proj) = main.parent() {
            let side = proj.join(session);
            if side.is_dir() {
                let rel = side.strip_prefix(from_dir).unwrap_or(Path::new(""));
                copy_dir(&side, &to_dir.join(rel))?;
            }
        }
        // checkpoints for /rewind
        let fh = from_dir.join("file-history").join(session);
        if fh.is_dir() {
            copy_dir(&fh, &to_dir.join("file-history").join(session))?;
        }
    }
    Ok(())
}

fn copy_dir(from: &Path, to: &Path) -> anyhow::Result<()> {
    std::fs::create_dir_all(to)?;
    for e in std::fs::read_dir(from)?.flatten() {
        let (src, dst) = (e.path(), to.join(e.file_name()));
        if src.is_dir() {
            copy_dir(&src, &dst)?;
        } else if src.extension().is_some_and(|x| x == "jsonl") {
            copy_jsonl(&src, &dst)?;
        } else if std::fs::metadata(&dst).map(|m| m.len()).ok() != std::fs::metadata(&src).map(|m| m.len()).ok() {
            std::fs::copy(&src, &dst)?;
        }
    }
    Ok(())
}

/// Copy a transcript over another account's copy of it, remembering which bytes came from the
/// source account so usage keeps them there. When the destination is an older copy (a prefix
/// of the source), only the new part is foreign to it.
fn copy_jsonl(src: &Path, dst: &Path) -> anyhow::Result<()> {
    let data = std::fs::read(src)?;
    let old = std::fs::read(dst).ok();
    if let Some(parent) = dst.parent() {
        std::fs::create_dir_all(parent)?;
    }
    let from = match &old {
        Some(o) if o.len() <= data.len() && data.starts_with(o) => o.len() as u64,
        Some(o) => {
            // the two copies went separate ways: keep the old one aside rather than lose it
            let bak = dst.with_extension(format!("jsonl.{}.bak", now_ms()));
            std::fs::write(&bak, o)?;
            0
        }
        None => 0,
    };
    if old.as_ref().is_some_and(|o| o.len() == data.len()) {
        return Ok(());
    }
    std::fs::write(dst, &data)?;
    crate::usage::mark_copied(dst, from, data.len() as u64);
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn limit_labels() {
        assert_eq!(kind_label("five_hour"), "5-hour");
        assert_eq!(kind_label("weekly"), "weekly");
        assert_eq!(kind_label("something"), "usage");
    }

    #[test]
    fn a_hit_belongs_to_one_account() {
        let mut s = State::default();
        assert_eq!(s.claim("claude", "default", 100), Claim::New);
        assert_eq!(s.claim("claude", "default", 100), Claim::Known);
        // the session was moved to "work" and forked there, limit message included
        assert_eq!(s.claim("claude", "work", 100), Claim::Copy);
        // "work" running out itself is another hit
        assert_eq!(s.claim("claude", "work", 200), Claim::New);
    }

    #[test]
    fn old_state_with_one_hit_on_two_accounts_is_repaired() {
        let text = r#"{"limits":[
            {"tool":"claude","id":"default","until":900,"kind":"seven_day","hit_at":100},
            {"tool":"claude","id":"work","until":900,"kind":"seven_day","hit_at":100}
        ],"moved":[],"handled":{}}"#;
        let s = serde_json::from_str::<State>(text).unwrap().repaired();
        assert!(is_limited(&s, "claude", "default", 500));
        assert!(!is_limited(&s, "claude", "work", 500));
        // two accounts that really both ran out stay limited, also after a reload
        let text = text.replacen("\"hit_at\":100", "\"hit_at\":50", 1);
        let s = serde_json::from_str::<State>(&text).unwrap().repaired();
        let s = serde_json::from_str::<State>(&serde_json::to_string(&s).unwrap()).unwrap().repaired();
        assert_eq!(s.limits.len(), 2);
    }

    #[test]
    fn copies_keep_attribution() {
        let dir = std::env::temp_dir().join(format!("hivetty-routing-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let (a, b) = (dir.join("a").join("s.jsonl"), dir.join("b").join("p").join("s.jsonl"));
        std::fs::create_dir_all(a.parent().unwrap()).unwrap();
        std::fs::write(&a, b"one\ntwo\n").unwrap();
        copy_jsonl(&a, &b).unwrap();
        assert_eq!(std::fs::read(&b).unwrap(), b"one\ntwo\n");
        // the session carried on in b, then goes back to a: a's old copy is a prefix
        std::fs::write(&b, b"one\ntwo\nthree\n").unwrap();
        copy_jsonl(&b, &a).unwrap();
        assert_eq!(std::fs::read(&a).unwrap(), b"one\ntwo\nthree\n");
        // diverged copies: the old one is kept aside
        std::fs::write(&b, b"other\n").unwrap();
        copy_jsonl(&a, &b).unwrap();
        let baks = std::fs::read_dir(b.parent().unwrap()).unwrap().filter(|e| e.as_ref().unwrap().file_name().to_string_lossy().ends_with(".bak")).count();
        assert_eq!(baks, 1);
        std::fs::remove_dir_all(&dir).ok();
    }
}
