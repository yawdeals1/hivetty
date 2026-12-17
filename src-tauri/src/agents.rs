//! Live coding-agent state per pane (working / waiting for approval / finished / idle), fed by
//! the agents' hooks (`agent.status` on the pipe) plus what the user types, and the actions
//! built on it: answering a permission prompt without switching to the pane (from the toast,
//! the attention menu or the agent board), pasting text to an agent, and broadcast input.

use crate::app::{emit_state, now_ms, AppState};
use hivetty_core::layout::PaneId;
use hivetty_core::model::{AgentState, AgentStatus};
use parking_lot::Mutex;
use std::collections::HashMap;
use std::sync::OnceLock;
use tauri::{AppHandle, Manager};

pub fn parse_state(s: &str) -> Option<AgentState> {
    Some(match s {
        "working" => AgentState::Working,
        "waiting" => AgentState::Waiting,
        "finished" => AgentState::Finished,
        "idle" => AgentState::Idle,
        _ => return None,
    })
}

/// Record what the agent in `pane` is doing. Returns false if the pane doesn't exist.
pub fn set_status(app: &AppHandle, pane: PaneId, agent: &str, state: AgentState, message: Option<String>) -> bool {
    let st = app.state::<AppState>();
    {
        let mut m = st.model.lock();
        let Some(p) = m.panes.get_mut(&pane) else { return false };
        let keep_since = p.status.as_ref().is_some_and(|s| s.state == state);
        let since = if keep_since { p.status.as_ref().map(|s| s.since).unwrap_or_else(now_ms) } else { now_ms() };
        // A new turn keeps the last answer on show until the next one replaces it.
        let message = message.map(|m| hivetty_core::hooks::truncate(m.trim(), 400)).filter(|m| !m.is_empty()).or_else(|| p.status.as_ref().and_then(|s| s.message.clone()));
        p.status = Some(AgentStatus { agent: agent.to_string(), state, since, message });
    }
    emit_state(app);
    true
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
    match p.status.as_mut() {
        Some(s) if s.state != AgentState::Idle => {
            s.state = AgentState::Idle;
            s.since = now_ms();
            true
        }
        _ => false,
    }
}

/// Keys that answer an approval prompt, per agent. `choice`: "allow" (once), "always", "deny".
pub fn answer_keys(agent: &str, choice: &str) -> Option<&'static str> {
    Some(match (agent, choice) {
        // Codex: y = yes, a = yes and don't ask again for this command, Esc = no
        ("codex", "allow") => "y",
        ("codex", "always") => "a",
        // Claude Code, Gemini CLI and most others number their options: 1 = yes, 2 = yes and
        // don't ask again; Esc always declines.
        (_, "allow") => "1",
        (_, "always") => "2",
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
    let status = st.model.lock().panes.get(&pane).and_then(|p| p.status.clone());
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

/// Answer the permission prompt in `pane` without focusing it.
pub fn answer(app: &AppHandle, pane: PaneId, choice: &str) -> anyhow::Result<()> {
    let st = app.state::<AppState>();
    let agent = {
        let m = st.model.lock();
        let p = m.panes.get(&pane).ok_or_else(|| anyhow::anyhow!("pane not found"))?;
        p.status.as_ref().map(|s| s.agent.clone()).or_else(|| p.agent.as_ref().map(|a| a.agent.clone())).unwrap_or_else(|| "claude".into())
    };
    let keys = answer_keys(&agent, choice).ok_or_else(|| anyhow::anyhow!("unknown answer {choice}"))?;
    if !user_input(app, pane, keys) {
        anyhow::bail!("that pane has no running terminal");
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

fn toast_panes() -> &'static Mutex<HashMap<i32, PaneId>> {
    static M: OnceLock<Mutex<HashMap<i32, PaneId>>> = OnceLock::new();
    M.get_or_init(Default::default)
}

/// An id for a toast about `pane`, so a click on it (or one of its buttons) finds the pane.
pub fn toast_id(pane: PaneId) -> i32 {
    use std::sync::atomic::{AtomicI32, Ordering};
    static NEXT: AtomicI32 = AtomicI32::new(1);
    let id = NEXT.fetch_add(1, Ordering::Relaxed);
    let mut m = toast_panes().lock();
    if m.len() > 256 {
        let cut = id - 128;
        m.retain(|k, _| *k > cut);
    }
    m.insert(id, pane);
    id
}

/// Register the Allow / Always / Deny buttons and handle clicks on toasts.
pub fn init_toasts(app: &AppHandle) {
    use tauri_plugin_notification::{Action, ActionType, NotificationExt};
    let n = app.notification();
    let actions = vec![
        Action::builder("allow", "Allow").build(),
        Action::builder("always", "Always allow").build(),
        Action::builder("deny", "Deny").build(),
    ];
    let _ = n.register_action_types(vec![ActionType::builder(TOAST_APPROVE).actions(actions).build()]);
    let handle = app.clone();
    let _ = n.on_action(move |a| {
        let Some(id) = a.notification().map(|n| n.id()) else { return };
        let Some(pane) = toast_panes().lock().get(&id).copied() else { return };
        let app = handle.clone();
        let action = a.action_id().to_string();
        std::thread::spawn(move || match action.as_str() {
            "allow" | "always" | "deny" => {
                if let Err(e) = answer(&app, pane, &action) {
                    eprintln!("hivetty: answering from the toast failed: {e:#}");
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
        assert_eq!(answer_keys("claude", "allow"), Some("1"));
        assert_eq!(answer_keys("claude", "always"), Some("2"));
        assert_eq!(answer_keys("codex", "allow"), Some("y"));
        assert_eq!(answer_keys("codex", "deny"), Some("\x1b"));
        assert_eq!(answer_keys("gemini", "nope"), None);
    }
}
