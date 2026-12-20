//! First-run welcome: which coding agents are installed and hooked up, whether the `hivetty`
//! CLI is on PATH outside Hivetty, and one-click fixes for both (the CLI's own `hivetty hooks
//! setup` and `hivetty setup-path`, so there is a single implementation of each).

use hivetty_core::pathenv;
use serde::Serialize;
use serde_json::Value;
use std::os::windows::process::CommandExt;
use std::path::PathBuf;
use std::process::{Command, Stdio};

const CREATE_NO_WINDOW: u32 = 0x0800_0000;
const MARKER: &str = "onboarded";

#[derive(Serialize)]
pub struct Status {
    /// Never dismissed on this machine/profile.
    pub first_run: bool,
    /// `hivetty hooks status --json`: [{ id, label, found, installed, file }]
    pub agents: Vec<Value>,
    pub cli: Option<String>,
    pub bin_dir: Option<String>,
    /// The CLI's folder is on the user's or the machine's PATH (new terminals outside Hivetty).
    pub on_path: bool,
    /// Dev build or isolated HIVETTY_HOME: the fix-it buttons would point real agent configs and
    /// PATH at a throwaway build, so they are refused.
    pub dev: bool,
}

fn marker() -> PathBuf {
    crate::config::data_dir().join(MARKER)
}

fn dev() -> bool {
    (cfg!(debug_assertions) || std::env::var_os("HIVETTY_HOME").is_some()) && std::env::var_os("HIVETTY_ALLOW_SETUP").is_none()
}

fn cli() -> Option<PathBuf> {
    crate::bundled::find("hivetty.exe")
}

fn run_cli(args: &[&str]) -> Result<String, String> {
    let exe = cli().ok_or("the hivetty command isn't installed next to the app")?;
    let out = Command::new(exe).args(args).stdin(Stdio::null()).creation_flags(CREATE_NO_WINDOW).output().map_err(|e| e.to_string())?;
    let text = format!("{}{}", String::from_utf8_lossy(&out.stdout), String::from_utf8_lossy(&out.stderr)).trim().to_string();
    if out.status.success() {
        Ok(text)
    } else {
        Err(if text.is_empty() { format!("exited with {}", out.status) } else { text })
    }
}

fn registry_path(machine: bool) -> String {
    use winreg::enums::{HKEY_CURRENT_USER, HKEY_LOCAL_MACHINE};
    use winreg::RegKey;
    let (root, sub) = if machine {
        (RegKey::predef(HKEY_LOCAL_MACHINE), r"SYSTEM\CurrentControlSet\Control\Session Manager\Environment")
    } else {
        (RegKey::predef(HKEY_CURRENT_USER), "Environment")
    };
    root.open_subkey(sub).and_then(|k| k.get_value::<String, _>("Path")).unwrap_or_default()
}

pub fn status() -> Status {
    let cli = cli();
    let bin_dir = cli.as_ref().and_then(|p| p.parent()).map(|d| d.display().to_string());
    let on_path = bin_dir.as_deref().is_some_and(|d| pathenv::contains(&registry_path(false), d) || pathenv::contains(&registry_path(true), d));
    let agents = run_cli(&["hooks", "status", "--json"]).ok().and_then(|t| serde_json::from_str::<Vec<Value>>(&t).ok()).unwrap_or_default();
    Status { first_run: !marker().exists(), agents, cli: cli.map(|p| p.display().to_string()), bin_dir, on_path, dev: dev() }
}

pub fn hooks_setup() -> Result<String, String> {
    if dev() {
        return Err("Disabled in development and HIVETTY_HOME builds (set HIVETTY_ALLOW_SETUP=1 to allow).".into());
    }
    run_cli(&["hooks", "setup"])
}

pub fn path_setup() -> Result<String, String> {
    if dev() {
        return Err("Disabled in development and HIVETTY_HOME builds (set HIVETTY_ALLOW_SETUP=1 to allow).".into());
    }
    let dir = cli().and_then(|p| p.parent().map(|d| d.display().to_string())).ok_or("the hivetty command isn't installed next to the app")?;
    run_cli(&["setup-path", "--add", &dir])
}

pub fn done() -> Result<(), String> {
    let p = marker();
    if let Some(d) = p.parent() {
        std::fs::create_dir_all(d).map_err(|e| e.to_string())?;
    }
    std::fs::write(p, format!("{}\n", env!("CARGO_PKG_VERSION"))).map_err(|e| e.to_string())
}
