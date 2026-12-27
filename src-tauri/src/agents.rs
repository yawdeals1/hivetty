//! Live coding-agent state per pane (working / waiting for approval / finished / idle), fed by
//! the agents' hooks (`agent.status` on the pipe) plus what the user types, and the actions
//! built on it: answering a permission prompt without switching to the pane (from the toast,
//! the attention menu or the agent board), pasting text to an agent, and broadcast input.

use crate::app::{emit_state, now_ms, AppState};
use hivetty_core::approval;
use hivetty_core::layout::PaneId;
use hivetty_core::model::{AgentState, AgentStatus};
use parking_lot::Mutex;
use serde_json::Value;
use std::collections::HashMap;
use std::sync::OnceLock;
use tauri::{AppHandle, Manager};
use tokio::sync::oneshot;

pub fn parse_state(s: &str) -> Option<AgentState> {
    Some(match s {
        "working" => AgentState::Working,
        "waiting" => AgentState::Waiting,
        "finished" => AgentState::Finished,
        "idle" => AgentState::Idle,
        _ => return None,
    })
}

/// A `PermissionRequest` hook waiting for a click. Dropping `tx` or sending None means "no
/// decision": the agent's own prompt in the terminal decides.
struct Pending {
    pane: PaneId,
    payload: Value,
    tx: oneshot::Sender<Option<Value>>,
}

#[derive(Default)]
pub struct Approvals(Mutex<HashMap<String, Pending>>);

/// Show a permission request on its pane. The receiver gets the hook's answer.
pub fn open_request(app: &AppHandle, pane: PaneId, agent: &str, payload: Value) -> Option<(String, oneshot::Receiver<Option<Value>>)> {
    let st = app.state::<AppState>();
    let id = uuid::Uuid::new_v4().to_string();
    let req = approval::preview(approval::describe(&id, &payload)?);
    let (line, _) = approval::summary(&req);
    let (tx, rx) = oneshot::channel();
    st.approvals.0.lock().insert(id.clone(), Pending { pane, payload, tx });
    {
        let mut m = st.model.lock();
        let Some(p) = m.panes.get_mut(&pane) else {
            drop(m);
            st.approvals.0.lock().remove(&id);
            return None;
        };
        let since = p.status.as_ref().filter(|s| s.state == AgentState::Waiting).map(|s| s.since).unwrap_or_else(now_ms);
        p.requests.push(req);
        p.status = Some(AgentStatus { agent: agent.to_string(), state: AgentState::Waiting, since, message: Some(line.clone()), prompt: None });
    }
    crate::app::deliver_notification(app, pane, Some("Claude Code".into()), line);
    Some((id, rx))
}

/// The full text of a pending request (the app state holds only its beginning).
pub fn request_detail(app: &AppHandle, id: &str) -> Option<approval::ToolRequest> {
    let st = app.state::<AppState>();
    let pending = st.approvals.0.lock();
    approval::describe(id, &pending.get(id)?.payload)
}

/// Take a request off its pane. When it was the last one, the agent moves on to `next`.
pub fn close_request(app: &AppHandle, id: &str, answer: Option<Value>, next: AgentState) -> bool {
    let st = app.state::<AppState>();
    let Some(p) = st.approvals.0.lock().remove(id) else { return false };
    let delivered = p.tx.send(answer).is_ok();
    {
        let mut m = st.model.lock();
        if let Some(pn) = m.panes.get_mut(&p.pane) {
            pn.requests.retain(|r| r.id != id);
            if pn.requests.is_empty() {
                if let Some(s) = pn.status.as_mut().filter(|s| s.state == AgentState::Waiting) {
                    s.state = next;
                    s.since = now_ms();
                }
            }
        }
    }
    emit_state(app);
    delivered
}

/// Record what the agent in `pane` is doing. Returns false if it was already known to be
/// waiting (its reminder needs no second notification) or the pane doesn't exist.
pub fn set_status(app: &AppHandle, pane: PaneId, agent: &str, state: AgentState, message: Option<String>) -> bool {
    let st = app.state::<AppState>();
    if state != AgentState::Waiting {
        // The turn is over or a new one began: its prompts are gone. A background subagent's
        // prompt outlives the main turn.
        let gone: Vec<String> = st.approvals.0.lock().iter().filter(|(_, p)| p.pane == pane && p.payload.get("agent_id").is_none_or(Value::is_null)).map(|(id, _)| id.clone()).collect();
        for id in gone {
            close_request(app, &id, None, state);
        }
    }
    {
        let mut m = st.model.lock();
        let Some(p) = m.panes.get_mut(&pane) else { return false };
        let same = p.status.as_ref().is_some_and(|s| s.state == state);
        if !p.requests.is_empty() || (same && state == AgentState::Waiting && agent == "claude") {
            return false;
        }
        let since = if same { p.status.as_ref().map(|s| s.since).unwrap_or_else(now_ms) } else { now_ms() };
        // A new turn keeps the last answer on show until the next one replaces it.
        let message = message.map(|m| hivetty_core::hooks::truncate(m.trim(), 400)).filter(|m| !m.is_empty()).or_else(|| p.status.as_ref().and_then(|s| s.message.clone()));
        // Claude Code is answered through its hook only. Without one (a question, a plan, a
        // session older than the hook) its options are unknown, so it's answered in the terminal.
        let prompt = (state == AgentState::Waiting && agent != "claude").then(|| uuid::Uuid::new_v4().to_string());
        p.status = Some(AgentStatus { agent: agent.to_string(), state, since, message, prompt });
    }
    emit_state(app);
    true
}

/// Would typing into this pane answer a permission prompt?
pub fn is_waiting(app: &AppHandle, pane: PaneId) -> bool {
    let st = app.state::<AppState>();
    let m = st.model.lock();
    m.panes.get(&pane).is_some_and(|p| !p.requests.is_empty() || p.status.as_ref().is_some_and(|s| s.state == AgentState::Waiting))
}

fn change_state(app: &AppHandle, pane: PaneId, state: AgentState) {
    let st = app.state::<AppState>();
    let changed = {
        let mut m = st.model.lock();
        match m.panes.get_mut(&pane).and_then(|p| p.status.as_mut()) {
            Some(s) if s.state != state => {
                s.state = state;
                s.since = now_ms();
                true
            }
            _ => false,
        }
    };
    if changed {
        emit_state(app);
    }
}

/// The shell's command finished (OSC 133 D): whatever agent ran in it has exited.
pub fn on_command_finished(p: &mut hivetty_core::model::Pane) -> bool {
    p.requests.clear();
    match p.status.as_mut() {
        Some(s) if s.state != AgentState::Idle => {
            s.state = AgentState::Idle;
            s.since = now_ms();
            true
        }
        _ => false,
    }
}

/// Keys that answer an approval prompt, for agents without a hook that takes the answer.
pub fn answer_keys(agent: &str, choice: &str) -> Option<&'static str> {
    Some(match (agent, choice) {
        // Codex: y = yes, a = yes and don't ask again for this command, Esc = no
        ("codex", "allow") => "y",
        ("codex", "always") => "a",
        // Claude Code takes answers through its hook, never as keys.
        ("claude", _) => return None,
        // Gemini CLI and most others: 1 = yes, Esc always declines. What option 2 grants differs
        // per prompt, so "always" isn't offered.
        (_, "allow") => "1",
        (_, "deny") => "\x1b",
        _ => return None,
    })
}

/// What the user typed into a pane (keyboard, broadcast, answers). Writes it and keeps the agent
/// state in step: answering a prompt, or submitting a prompt to an agent without a "prompt
/// submitted" hook, starts a turn.
pub fn user_input(app: &AppHandle, pane: PaneId, data: &str) -> bool {
    let st = app.state::<AppState>();
    let ok = st.ptys.write(pane, data.as_bytes());
    let (status, first) = st.model.lock().panes.get(&pane).map(|p| (p.status.clone(), p.requests.first().map(|r| r.id.clone()))).unwrap_or_default();
    if let Some(id) = first {
        // Answered in the terminal: retire the oldest request, which is the prompt on screen.
        // (Claude Code only ends the hook by itself when the answer is Esc.)
        let digit = data.len() == 1 && data.as_bytes()[0].is_ascii_digit();
        if data == "\x1b" || data.contains('\r') || digit {
            close_request(app, &id, None, if data == "\x1b" { AgentState::Finished } else { AgentState::Working });
        }
        return ok;
    }
    if let Some(s) = status {
        let next = match s.state {
            AgentState::Waiting if data == "\x1b" => Some(AgentState::Finished),
            AgentState::Waiting if data.contains('\r') || (data.chars().count() == 1 && "123yaYA".contains(data)) => Some(AgentState::Working),
            // Claude Code reports submitted prompts itself (UserPromptSubmit)
            AgentState::Finished | AgentState::Idle if s.agent != "claude" && data.ends_with('\r') && data.len() > 1 => Some(AgentState::Working),
            _ => None,
        };
        if let Some(n) = next {
            change_state(app, pane, n);
        }
    }
    ok
}

const GONE: &str = "that prompt was already answered";

/// Answer one permission prompt without focusing its pane. `prompt` says which: it fails when that
/// prompt is no longer waiting, so an old notification can't answer a newer one.
pub fn answer(app: &AppHandle, pane: PaneId, prompt: &str, choice: &str) -> anyhow::Result<()> {
    let st = app.state::<AppState>();
    let decision = st.approvals.0.lock().get(prompt).filter(|p| p.pane == pane).map(|p| approval::decision(choice, &p.payload));
    if let Some(d) = decision {
        let d = d.ok_or_else(|| anyhow::anyhow!("this prompt has no \"{choice}\" option"))?;
        if !close_request(app, prompt, Some(d), AgentState::Working) {
            anyhow::bail!(GONE);
        }
    } else {
        let keys = {
            let mut m = st.model.lock();
            let s = m.panes.get_mut(&pane).and_then(|p| p.status.as_mut()).filter(|s| s.state == AgentState::Waiting && s.prompt.as_deref() == Some(prompt)).ok_or_else(|| anyhow::anyhow!(GONE))?;
            let keys = answer_keys(&s.agent, choice).ok_or_else(|| anyhow::anyhow!("this prompt has no \"{choice}\" option"))?;
            s.prompt = None; // one answer per prompt
            keys
        };
        if !user_input(app, pane, keys) {
            anyhow::bail!("that pane has no running terminal");
        }
    }
    st.model.lock().mark_pane_read(pane);
    emit_state(app);
    Ok(())
}

/// Paste `text` into a pane as one bracketed paste (so agents and shells take it as a paste,
/// not keystrokes), then optionally press Enter.
pub fn paste(app: &AppHandle, pane: PaneId, text: &str, submit: bool) -> anyhow::Result<()> {
    let st = app.state::<AppState>();
    let multiline = text.contains('\n');
    let body = if multiline { format!("\x1b[200~{}\x1b[201~", text.replace("\r\n", "\n").replace('\n', "\r")) } else { text.to_string() };
    if !st.ptys.write(pane, body.as_bytes()) {
        anyhow::bail!("that pane has no running terminal");
    }
    if submit {
        // A moment after the paste, or TUI agents fold the Enter into the pasted text.
        let app = app.clone();
        let delay = if multiline { 150 } else { 30 };
        std::thread::spawn(move || {
            std::thread::sleep(std::time::Duration::from_millis(delay));
            user_input(&app, pane, "\r");
        });
    }
    Ok(())
}

/// Type the same text into several panes. Returns how many received it.
pub fn broadcast(app: &AppHandle, panes: &[PaneId], text: &str, submit: bool) -> usize {
    panes.iter().filter(|p| paste(app, **p, text, submit).is_ok()).count()
}

// ---- toast buttons ----

pub const TOAST_APPROVE: &str = "hivetty-approve";

type Toasts = Mutex<HashMap<i32, (PaneId, Option<String>)>>;

fn toast_panes() -> &'static Toasts {
    static M: OnceLock<Toasts> = OnceLock::new();
    M.get_or_init(Default::default)
}

/// An id for a toast about `pane`, so a click on it (or one of its buttons) finds the pane and the
/// very prompt it was shown for.
pub fn toast_id(pane: PaneId, prompt: Option<String>) -> i32 {
    use std::sync::atomic::{AtomicI32, Ordering};
    static NEXT: AtomicI32 = AtomicI32::new(1);
    let id = NEXT.fetch_add(1, Ordering::Relaxed);
    let mut m = toast_panes().lock();
    if m.len() > 256 {
        let cut = id - 128;
        m.retain(|k, _| *k > cut);
    }
    m.insert(id, (pane, prompt));
    id
}

/// Register the Allow / Deny buttons and handle clicks on toasts.
pub fn init_toasts(app: &AppHandle) {
    use tauri_plugin_notification::{Action, ActionType, NotificationExt};
    let n = app.notification();
    let actions = vec![
        Action::builder("allow", "Allow").build(),
        Action::builder("deny", "Deny").build(),
    ];
    let _ = n.register_action_types(vec![ActionType::builder(TOAST_APPROVE).actions(actions).build()]);
    let handle = app.clone();
    let _ = n.on_action(move |a| {
        let Some(id) = a.notification().map(|n| n.id()) else { return };
        let Some((pane, prompt)) = toast_panes().lock().get(&id).cloned() else { return };
        let app = handle.clone();
        let action = a.action_id().to_string();
        std::thread::spawn(move || match action.as_str() {
            "allow" | "deny" => {
                if let Err(e) = answer(&app, pane, prompt.as_deref().unwrap_or_default(), &action) {
                    hivetty_core::logln!("hivetty: answering from the toast failed: {e:#}");
                }
            }
            _ => {
                // a click on the toast itself: show that session
                crate::app::focus_window(&app);
                if app.state::<AppState>().model.lock().focus_pane(pane) {
                    emit_state(&app);
                }
            }
        });
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn keys_per_agent() {
        assert_eq!(answer_keys("claude", "allow"), None);
        assert_eq!(answer_keys("gemini", "allow"), Some("1"));
        assert_eq!(answer_keys("gemini", "always"), None);
        assert_eq!(answer_keys("codex", "allow"), Some("y"));
        assert_eq!(answer_keys("codex", "deny"), Some("\x1b"));
        assert_eq!(answer_keys("gemini", "nope"), None);
    }
}
