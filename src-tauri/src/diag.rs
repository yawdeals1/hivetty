//! Log files, crash capture and the "copy diagnostics" report.

use crate::app::AppState;
use hivetty_core::{logfile, logln, redact::redact};
use std::path::PathBuf;
use std::sync::atomic::Ordering;
use tauri::{AppHandle, Manager};

pub fn log_dir() -> PathBuf {
    crate::config::data_dir().join("logs")
}

pub fn init() {
    logfile::init(&log_dir(), "hivetty");
    // SAFETY: the filter only reads the record Windows passes it.
    unsafe { windows_sys::Win32::System::Diagnostics::Debug::SetUnhandledExceptionFilter(Some(on_fault)) };
    logln!("hivetty {} starting (pid {})", env!("CARGO_PKG_VERSION"), std::process::id());
    // For checking crash capture itself.
    match std::env::var("HIVETTY_DEBUG_CRASH").as_deref() {
        Ok("panic") => panic!("HIVETTY_DEBUG_CRASH"),
        Ok("fault") => unsafe { std::ptr::null_mut::<u8>().write_volatile(1) },
        _ => {}
    }
}

/// A native crash (access violation, stack overflow, ...): note where, then let Windows go on.
unsafe extern "system" fn on_fault(info: *const windows_sys::Win32::System::Diagnostics::Debug::EXCEPTION_POINTERS) -> i32 {
    use windows_sys::Win32::System::LibraryLoader::{GetModuleFileNameW, GetModuleHandleExW, GET_MODULE_HANDLE_EX_FLAG_FROM_ADDRESS, GET_MODULE_HANDLE_EX_FLAG_UNCHANGED_REFCOUNT};
    if let Some(r) = info.as_ref().and_then(|i| i.ExceptionRecord.as_ref()) {
        let mut module = std::ptr::null_mut();
        GetModuleHandleExW(GET_MODULE_HANDLE_EX_FLAG_FROM_ADDRESS | GET_MODULE_HANDLE_EX_FLAG_UNCHANGED_REFCOUNT, r.ExceptionAddress.cast(), &mut module);
        let mut name = [0u16; 260];
        let n = GetModuleFileNameW(module, name.as_mut_ptr(), name.len() as u32) as usize;
        let offset = (r.ExceptionAddress as usize).wrapping_sub(module as usize);
        logfile::crash(&format!("native exception 0x{:08x} at {}+0x{offset:x}", r.ExceptionCode as u32, String::from_utf16_lossy(&name[..n])));
    }
    0 // EXCEPTION_CONTINUE_SEARCH
}

fn windows_version() -> String {
    use winreg::{enums::HKEY_LOCAL_MACHINE, RegKey};
    let k = RegKey::predef(HKEY_LOCAL_MACHINE).open_subkey(r"SOFTWARE\Microsoft\Windows NT\CurrentVersion");
    let get = |n: &str| k.as_ref().ok().and_then(|k| k.get_value::<String, _>(n).ok()).unwrap_or_default();
    let ubr: u32 = k.as_ref().ok().and_then(|k| k.get_value("UBR").ok()).unwrap_or(0);
    format!("{} (build {}.{ubr})", get("DisplayVersion"), get("CurrentBuildNumber"))
}

/// Plain text for a bug report. No terminal contents, no commands, no workspace names.
pub fn report(app: &AppHandle) -> String {
    let st = app.state::<AppState>();
    let mut out = format!("Hivetty {}\n", env!("CARGO_PKG_VERSION"));
    let mut line = |k: &str, v: String| out.push_str(&format!("{k}: {v}\n"));
    line("Windows", windows_version());
    line("WebView2", tauri::webview_version().unwrap_or_else(|e| e.to_string()));
    line("ConPTY", if hivetty_core::conpty::in_use().is_some() { "bundled" } else { "inbox" }.into());
    line("Running for", format!("{} s", crate::perf::since_start().as_secs()));
    {
        let m = st.model.lock();
        line("Open", format!("{} workspaces, {} panes, {} permission requests", m.workspaces.len(), m.panes.len(), m.panes.values().map(|p| p.requests.len()).sum::<usize>()));
    }
    line("Window focused", st.focused.load(Ordering::Relaxed).to_string());
    // Before taking the config lock: it takes it too.
    let channel = crate::updater::status(app).channel;
    {
        let c = st.config.lock();
        let c2 = &c.config;
        line("Settings", format!("persistent={} restore={} hooks={} channel={}", c2.session.persistent, c2.session.restore, c2.terminal.agent_hooks, channel));
        for w in &c.warnings {
            line("Settings warning", w.clone());
        }
    }
    line("Session host", if st.ptys.existing_host().is_some() { "running" } else { "not running" }.into());
    let dir = log_dir();
    if let Some(p) = logfile::crashes(&dir).last() {
        out.push_str(&format!("\n--- latest crash ({}) ---\n{}\n", p.file_name().unwrap_or_default().to_string_lossy(), logfile::tail(p, 60)));
    }
    for name in ["hivetty", "host"] {
        let t = logfile::tail(&dir.join(format!("{name}.log")), 150);
        if !t.is_empty() {
            out.push_str(&format!("\n--- {name}.log ---\n{t}\n"));
        }
    }
    let out = redact(&out);
    match std::env::var("USERPROFILE") {
        Ok(h) if !h.is_empty() => out.replace(&h, "%USERPROFILE%").replace(&h.replace('\\', "/"), "%USERPROFILE%"),
        _ => out,
    }
}
