//! Quake-style global hotkey (`window.global_hotkey`): a system-wide chord that brings Hivetty to
//! the front from any app, or hides it when it's already in front.

use crate::app::AppState;
use parking_lot::Mutex;
use std::str::FromStr;
use tauri::{AppHandle, Manager, Runtime};
use tauri_plugin_global_shortcut::{GlobalShortcutExt, Shortcut, ShortcutState};

/// The chord currently registered (as written in the config), so unchanged configs don't
/// re-register (which would briefly drop the hotkey).
static CURRENT: Mutex<Option<String>> = Mutex::new(None);

pub fn plugin<R: Runtime>() -> tauri::plugin::TauriPlugin<R> {
    tauri_plugin_global_shortcut::Builder::new()
        .with_handler(|app, _shortcut, event| {
            if event.state() == ShortcutState::Pressed {
                toggle(app);
            }
        })
        .build()
}

/// Hivetty's chord spelling ("ctrl+shift+`", "win+alt+h") → the plugin's ("ctrl+shift+Backquote").
pub fn parse(chord: &str) -> Result<Shortcut, String> {
    let parts: Vec<String> = chord
        .split('+')
        .map(|t| t.trim())
        .filter(|t| !t.is_empty())
        .map(|t| match t.to_ascii_lowercase().as_str() {
            "win" | "meta" | "windows" => "super".to_string(),
            "esc" => "Escape".to_string(),
            "arrowup" => "ArrowUp".to_string(),
            "arrowdown" => "ArrowDown".to_string(),
            "arrowleft" => "ArrowLeft".to_string(),
            "arrowright" => "ArrowRight".to_string(),
            _ => t.to_string(),
        })
        .collect();
    // a trailing "+" means the plus key itself ("ctrl++")
    let mut s = parts.join("+");
    if chord.trim_end().ends_with("++") {
        s.push_str("+Equal");
    }
    let sc = Shortcut::from_str(&s).map_err(|e| format!("window.global_hotkey `{chord}`: {e}"))?;
    // a bare letter would swallow that key in every app; function keys are fine alone
    let key = format!("{:?}", sc.key);
    let fkey = key.len() <= 3 && key.starts_with('F') && key[1..].parse::<u8>().is_ok();
    if sc.mods.is_empty() && !fkey {
        return Err(format!("window.global_hotkey `{chord}` needs a modifier (ctrl, alt, shift or win), or use a function key"));
    }
    Ok(sc)
}

/// Register the configured chord (replacing the previous one). Returns a problem to show in
/// Settings, e.g. when another app already owns the chord.
pub fn apply(app: &AppHandle) -> Option<String> {
    let want = app.state::<AppState>().config.lock().config.window.global_hotkey.clone().map(|s| s.trim().to_string()).filter(|s| !s.is_empty());
    let mut cur = CURRENT.lock();
    if *cur == want {
        return None;
    }
    let gs = app.global_shortcut();
    if let Some(old) = cur.take().and_then(|c| parse(&c).ok()) {
        let _ = gs.unregister(old);
    }
    let chord = want?;
    let sc = match parse(&chord) {
        Ok(sc) => sc,
        Err(e) => return Some(e),
    };
    match gs.register(sc) {
        Ok(()) => {
            *cur = Some(chord);
            None
        }
        Err(e) => Some(format!("window.global_hotkey `{chord}` couldn't be registered (another app may use it): {e}")),
    }
}

/// Show + focus the main window, or hide it if it's already the active window.
pub fn toggle<R: Runtime>(app: &AppHandle<R>) {
    let Some(w) = app.get_window("main") else { return };
    let visible = w.is_visible().unwrap_or(false);
    let minimized = w.is_minimized().unwrap_or(false);
    let focused = w.is_focused().unwrap_or(false);
    if visible && !minimized && focused {
        let minimize = app.try_state::<AppState>().is_some_and(|st| st.config.lock().config.window.hotkey_minimizes);
        let _ = if minimize { w.minimize() } else { w.hide() };
        return;
    }
    let _ = w.show();
    if minimized {
        let _ = w.unminimize();
    }
    let _ = w.set_focus();
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn chords() {
        assert!(parse("ctrl+`").is_ok());
        assert!(parse("win+alt+h").is_ok());
        assert!(parse("Ctrl+Shift+Space").is_ok());
        assert!(parse("f12").is_ok());
        assert!(parse("h").is_err());
        assert!(parse("ctrl+nope").is_err());
    }
}
