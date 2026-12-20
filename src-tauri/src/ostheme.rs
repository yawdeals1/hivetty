//! Windows' light/dark app mode, for `follow_os_theme`.
//!
//! The webview's `prefers-color-scheme` can't be used: the UI sets the window theme to match its
//! interface theme, and WebView2 then reports that forced theme instead of the system's. So the
//! setting is read from the registry and watched there.

use tauri::{AppHandle, Emitter};
use winreg::enums::{HKEY_CURRENT_USER, KEY_NOTIFY, KEY_READ};
use winreg::RegKey;

const KEY: &str = r"Software\Microsoft\Windows\CurrentVersion\Themes\Personalize";

fn read(k: &RegKey) -> bool {
    k.get_value::<u32, _>("AppsUseLightTheme").map(|v| v != 0).unwrap_or(false)
}

/// Whether apps should use their light theme.
pub fn is_light() -> bool {
    RegKey::predef(HKEY_CURRENT_USER).open_subkey(KEY).map(|k| read(&k)).unwrap_or(false)
}

/// Emit `os-theme` ({ light }) whenever the app mode changes.
pub fn watch(app: AppHandle) {
    use windows_sys::Win32::System::Registry::{RegNotifyChangeKeyValue, REG_NOTIFY_CHANGE_LAST_SET};
    std::thread::Builder::new()
        .name("os-theme".into())
        .spawn(move || {
            let Ok(key) = RegKey::predef(HKEY_CURRENT_USER).open_subkey_with_flags(KEY, KEY_READ | KEY_NOTIFY) else { return };
            let mut last = read(&key);
            loop {
                // Blocks until a value under the key changes.
                // SAFETY: `key` stays open for the whole loop.
                let rc = unsafe { RegNotifyChangeKeyValue(key.raw_handle() as _, 0, REG_NOTIFY_CHANGE_LAST_SET, std::ptr::null_mut(), 0) };
                if rc != 0 {
                    return;
                }
                let now = read(&key);
                if now != last {
                    last = now;
                    let _ = app.emit("os-theme", serde_json::json!({ "light": now }));
                }
            }
        })
        .ok();
}
