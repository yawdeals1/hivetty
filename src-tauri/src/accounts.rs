//! Several Claude Code / Codex logins side by side. Each extra account is its own config folder;
//! terminals in a workspace that picked it get CLAUDE_CONFIG_DIR / CODEX_HOME pointing there, so
//! two workspaces can run agents on different accounts at the same time.
//!
//! "default" is always the tool's own login (~/.claude, ~/.codex): no override.

use crate::app::{emit_state, AppState};
use hivetty_core::config::{Account, ACCOUNT_TOOLS, DEFAULT_ACCOUNT};
use hivetty_core::model::WorkspaceId;
use serde::Serialize;
use serde_json::Value;
use std::os::windows::process::CommandExt;
use std::path::{Path, PathBuf};
use tauri::{AppHandle, Manager};

const CREATE_NO_WINDOW: u32 = 0x0800_0000;

fn home() -> PathBuf {
    std::env::var_os("USERPROFILE").map(PathBuf::from).unwrap_or_else(|| PathBuf::from("."))
}

/// Environment variable that points `tool` at a config folder.
pub fn env_var(tool: &str) -> &'static str {
    match tool {
        "codex" => "CODEX_HOME",
        _ => "CLAUDE_CONFIG_DIR",
    }
}

pub fn label(tool: &str) -> &'static str {
    match tool {
        "codex" => "Codex",
        _ => "Claude Code",
    }
}

/// The tool's own config folder (what "default" uses).
fn default_dir(tool: &str) -> PathBuf {
    if let Some(d) = std::env::var_os(env_var(tool)) {
        return PathBuf::from(d);
    }
    home().join(if tool == "codex" { ".codex" } else { ".claude" })
}

pub fn managed_root() -> PathBuf {
    crate::config::data_dir().join("accounts")
}

pub fn dir_of(tool: &str, a: &Account) -> PathBuf {
    match &a.dir {
        Some(d) => PathBuf::from(d),
        None => managed_root().join(tool).join(&a.id),
    }
}

/// The account id new terminals in `ws` would use for `tool` before routing: the workspace's
/// pick, else the settings default ("default" = the tool's own login).
pub fn preferred(app: &AppHandle, ws: Option<WorkspaceId>, tool: &str) -> String {
    let st = app.state::<AppState>();
    let pick = ws.and_then(|w| {
        let m = st.model.lock();
        m.ws_index(w).and_then(|i| m.workspaces[i].accounts.get(tool).cloned())
    });
    let cfg = st.config.lock().config.accounts.clone();
    cfg.effective(tool, pick.as_deref()).map(|a| a.id.clone()).unwrap_or_else(|| DEFAULT_ACCOUNT.to_string())
}

/// The account new terminals in `ws` use for `tool` now: the preferred one, unless it is out of
/// its plan limit and routing picked another.
pub fn resolved(app: &AppHandle, ws: Option<WorkspaceId>, tool: &str) -> String {
    crate::routing::route(app, tool, &preferred(app, ws, tool))
}

/// Config folder of an account id (the tool's own folder for "default").
pub fn dir_of_id(app: &AppHandle, tool: &str, id: &str) -> Option<PathBuf> {
    if id == DEFAULT_ACCOUNT {
        return Some(default_dir(tool));
    }
    let cfg = app.state::<AppState>().config.lock().config.accounts.clone();
    cfg.list(tool).iter().find(|a| a.id == id).map(|a| dir_of(tool, a))
}

/// Display name of an account id.
pub fn name_of(app: &AppHandle, tool: &str, id: &str) -> String {
    if id == DEFAULT_ACCOUNT {
        return format!("{} login", label(tool));
    }
    let cfg = app.state::<AppState>().config.lock().config.accounts.clone();
    cfg.list(tool).iter().find(|a| a.id == id).map(|a| a.name.clone()).unwrap_or_else(|| id.to_string())
}

/// Whether an account has a login (routing only moves work to signed-in accounts).
pub fn signed_in(app: &AppHandle, tool: &str, id: &str) -> bool {
    match dir_of_id(app, tool, id) {
        Some(dir) => login_state(tool, &dir, id == DEFAULT_ACCOUNT).0,
        None => false,
    }
}

/// CLAUDE_CONFIG_DIR / CODEX_HOME for new terminals in `ws` (empty when it uses default logins).
pub fn env_for(app: &AppHandle, ws: Option<WorkspaceId>) -> Vec<(String, String)> {
    let cfg = app.state::<AppState>().config.lock().config.accounts.clone();
    ACCOUNT_TOOLS
        .iter()
        .filter_map(|tool| {
            let id = resolved(app, ws, tool);
            let a = cfg.list(tool).iter().find(|a| a.id == id)?;
            Some((env_var(tool).to_string(), dir_of(tool, a).display().to_string()))
        })
        .collect()
}

fn env_dir() -> PathBuf {
    managed_root().join("env")
}

/// The file a workspace's shells re-read before each command (HIVETTY_ACCOUNT_ENV), so picking
/// an account also reaches terminals that were already open, not just ones started afterwards.
pub fn env_file(ws: WorkspaceId) -> PathBuf {
    env_dir().join(format!("{ws}.env"))
}

/// `NAME=value` per account variable; an empty value means "unset". With no override the value
/// is what a fresh shell would inherit from Hivetty itself.
fn env_file_text(app: &AppHandle, ws: WorkspaceId) -> String {
    let set = env_for(app, Some(ws));
    ACCOUNT_TOOLS
        .iter()
        .map(|tool| {
            let name = env_var(tool);
            let v = set.iter().find(|(n, _)| n == name).map(|(_, v)| v.clone()).or_else(|| std::env::var(name).ok()).unwrap_or_default();
            format!("{name}={v}\n")
        })
        .collect()
}

/// Bring a workspace's account file up to date (no write when nothing changed).
pub fn write_env_file(app: &AppHandle, ws: WorkspaceId) {
    let p = env_file(ws);
    let text = env_file_text(app, ws);
    if std::fs::read_to_string(&p).ok().as_deref() == Some(text.as_str()) {
        return;
    }
    if crate::config::write_atomic(&p, text.as_bytes()).is_err() {
        // a shell reading it at that instant blocks the rename; write in place instead
        let _ = std::fs::write(&p, text.as_bytes());
    }
}

/// Refresh every workspace's account file (the settings default changed). `prune`: also delete
/// files of workspaces that no longer exist.
pub fn sync_env_files(app: &AppHandle, prune: bool) {
    let ids: Vec<WorkspaceId> = app.state::<AppState>().model.lock().workspaces.iter().map(|w| w.id).collect();
    for ws in &ids {
        write_env_file(app, *ws);
    }
    if prune {
        let keep: std::collections::HashSet<String> = ids.iter().map(|w| format!("{w}.env")).collect();
        for e in std::fs::read_dir(env_dir()).into_iter().flatten().flatten() {
            let name = e.file_name().to_string_lossy().to_string();
            if !keep.contains(&name) {
                let _ = std::fs::remove_file(e.path());
            }
        }
    }
}

/// Settings file of a Claude config folder.
fn claude_settings(dir: &Path) -> PathBuf {
    dir.join("settings.json")
}

/// Keep an extra Claude login looking like the main one. Claude's first-run setup writes
/// `"theme": "auto"` into a new account's settings, which renders differently from the main
/// login (dark unless picked otherwise). Only an unset or "auto" theme is changed, so a theme
/// picked on purpose for that account stays.
pub fn match_look(tool: &str, dir: &Path) {
    if tool != "claude" {
        return;
    }
    let main = read_json(&claude_settings(&default_dir(tool))).unwrap_or(Value::Null);
    let want = main.get("theme").and_then(Value::as_str).unwrap_or("dark").to_string();
    let path = claude_settings(dir);
    let mut cur = match read_json(&path) {
        Some(Value::Object(m)) => m,
        Some(_) => return, // not ours to fix
        None if path.exists() => return,
        None => serde_json::Map::new(),
    };
    let have = cur.get("theme").and_then(Value::as_str);
    if have == Some(want.as_str()) || !matches!(have, None | Some("auto")) {
        return;
    }
    cur.insert("theme".into(), Value::String(want));
    if let Ok(text) = serde_json::to_string_pretty(&Value::Object(cur)) {
        if let Err(e) = crate::config::write_atomic(&path, text.as_bytes()) {
            hivetty_core::logln!("updating {}: {e}", path.display());
        }
    }
}

#[derive(Serialize)]
pub struct Status {
    pub tool: String,
    pub id: String,
    pub name: String,
    pub dir: String,
    pub signed_in: bool,
    /// Email (or "API key") of the signed-in login, when the tool records it.
    pub who: Option<String>,
    /// The settings default for new terminals.
    pub is_default: bool,
    /// Folder Hivetty created (removal can delete it).
    pub managed: bool,
}

fn read_json(p: &Path) -> Option<Value> {
    serde_json::from_str(&std::fs::read_to_string(p).ok()?).ok()
}

/// Email claim of a JWT (display only; nothing is verified or sent anywhere).
fn jwt_email(token: &str) -> Option<String> {
    use base64::Engine;
    let payload = token.split('.').nth(1)?;
    let bytes = base64::engine::general_purpose::URL_SAFE_NO_PAD.decode(payload.trim_end_matches('=')).ok()?;
    let v: Value = serde_json::from_slice(&bytes).ok()?;
    v.get("email").and_then(Value::as_str).map(str::to_string)
}

/// (signed in, who) for a config folder.
fn login_state(tool: &str, dir: &Path, is_tool_default: bool) -> (bool, Option<String>) {
    if tool == "codex" {
        let Some(auth) = read_json(&dir.join("auth.json")) else { return (false, None) };
        let email = auth.pointer("/tokens/id_token").and_then(Value::as_str).and_then(jwt_email);
        let key = auth.get("OPENAI_API_KEY").and_then(Value::as_str).is_some_and(|k| !k.is_empty());
        let signed = email.is_some() || key || auth.get("tokens").is_some_and(|t| !t.is_null());
        return (signed, email.or_else(|| key.then(|| "API key".to_string())));
    }
    let signed = dir.join(".credentials.json").is_file();
    // Claude keeps account info in .claude.json: inside the config folder when one is set,
    // otherwise next to it in the home folder.
    let info = if is_tool_default && std::env::var_os("CLAUDE_CONFIG_DIR").is_none() { home().join(".claude.json") } else { dir.join(".claude.json") };
    let email = signed.then(|| read_json(&info)).flatten().and_then(|v| v.pointer("/oauthAccount/emailAddress").and_then(Value::as_str).map(str::to_string));
    (signed, email)
}

pub fn status(app: &AppHandle) -> Vec<Status> {
    let cfg = app.state::<AppState>().config.lock().config.accounts.clone();
    let mut out = Vec::new();
    for tool in ACCOUNT_TOOLS {
        let def = cfg.default_for(tool).filter(|d| *d != DEFAULT_ACCOUNT && cfg.list(tool).iter().any(|a| a.id == *d));
        let dir = default_dir(tool);
        let (signed_in, who) = login_state(tool, &dir, true);
        out.push(Status { tool: tool.into(), id: DEFAULT_ACCOUNT.into(), name: format!("{} login", label(tool)), dir: dir.display().to_string(), signed_in, who, is_default: def.is_none(), managed: false });
        for a in cfg.list(tool) {
            let dir = dir_of(tool, a);
            let (signed_in, who) = login_state(tool, &dir, false);
            out.push(Status { tool: tool.into(), id: a.id.clone(), name: a.name.clone(), dir: dir.display().to_string(), signed_in, who, is_default: def == Some(a.id.as_str()), managed: a.dir.is_none() });
        }
    }
    out
}

fn slug(name: &str) -> String {
    let mut s = String::new();
    for c in name.trim().chars() {
        if c.is_ascii_alphanumeric() {
            s.push(c.to_ascii_lowercase());
        } else if !s.ends_with('-') && !s.is_empty() {
            s.push('-');
        }
    }
    let s = s.trim_end_matches('-').to_string();
    if s.is_empty() || s == DEFAULT_ACCOUNT {
        "account".into()
    } else {
        s
    }
}

/// Settings worth carrying over to a new login (never credentials, history or projects).
fn shared_items(tool: &str) -> &'static [&'static str] {
    match tool {
        "codex" => &["config.toml", "AGENTS.md", "prompts", "skills"],
        _ => &["settings.json", "CLAUDE.md", "keybindings.json", "agents", "commands", "skills", "output-styles"],
    }
}

fn copy_tree(from: &Path, to: &Path) -> std::io::Result<()> {
    if from.is_dir() {
        std::fs::create_dir_all(to)?;
        for e in std::fs::read_dir(from)? {
            let e = e?;
            copy_tree(&e.path(), &to.join(e.file_name()))?;
        }
    } else if from.is_file() {
        std::fs::copy(from, to)?;
    }
    Ok(())
}

/// Install Hivetty's notification hooks into an account's folder (same as the default login gets).
pub fn install_hooks(app: &AppHandle, tool: &str, dir: &Path) {
    if !app.state::<AppState>().config.lock().config.terminal.agent_hooks {
        return;
    }
    // A dev build only touches folders under an isolated HIVETTY_HOME.
    if cfg!(debug_assertions) && std::env::var_os("HIVETTY_HOME").is_none() {
        return;
    }
    let Some(cli) = crate::bundled::find("hivetty.exe") else { return };
    let out = std::process::Command::new(cli)
        .args(["hooks", "setup", "--agent", tool])
        .env(env_var(tool), dir)
        .stdin(std::process::Stdio::null())
        .creation_flags(CREATE_NO_WINDOW)
        .output();
    if let Some(o) = out.ok().filter(|o| !o.status.success()) {
        hivetty_core::logln!("hooks setup for {}: {}", dir.display(), String::from_utf8_lossy(&o.stderr).trim());
    }
}

/// Startup: keep hooks current in every extra account folder.
pub fn ensure_hooks(app: &AppHandle) {
    let app = app.clone();
    std::thread::Builder::new()
        .name("account-hooks".into())
        .spawn(move || {
            let cfg = app.state::<AppState>().config.lock().config.accounts.clone();
            for tool in ACCOUNT_TOOLS {
                for a in cfg.list(tool) {
                    let dir = dir_of(tool, a);
                    if dir.is_dir() {
                        match_look(tool, &dir);
                        install_hooks(&app, tool, &dir);
                    }
                }
            }
            crate::app::wait_restored();
            sync_env_files(&app, true);
        })
        .ok();
}

fn save_list(app: &AppHandle, tool: &str, list: &[Account]) -> Result<(), String> {
    crate::config::set(app, &["accounts".into(), tool.into()], Some(serde_json::to_value(list).map_err(|e| e.to_string())?)).map(|_| ())
}

/// Add an account. `dir`: use an existing config folder instead of a new one.
pub fn add(app: &AppHandle, tool: &str, name: &str, dir: Option<String>, copy_settings: bool) -> Result<Account, String> {
    if !ACCOUNT_TOOLS.contains(&tool) {
        return Err(format!("unknown tool {tool}"));
    }
    let name = name.trim();
    if name.is_empty() {
        return Err("give the account a name".into());
    }
    let mut list = app.state::<AppState>().config.lock().config.accounts.list(tool).to_vec();
    let base = slug(name);
    let mut id = base.clone();
    let mut n = 2;
    while list.iter().any(|a| a.id == id) {
        id = format!("{base}-{n}");
        n += 1;
    }
    let dir = dir.map(|d| d.trim().to_string()).filter(|d| !d.is_empty());
    if let Some(d) = &dir {
        if !Path::new(d).is_dir() {
            return Err(format!("{d} isn't a folder"));
        }
    }
    let account = Account { id, name: name.to_string(), dir };
    let folder = dir_of(tool, &account);
    std::fs::create_dir_all(&folder).map_err(|e| format!("creating {}: {e}", folder.display()))?;
    if copy_settings && account.dir.is_none() {
        let from = default_dir(tool);
        for item in shared_items(tool) {
            let (src, dst) = (from.join(item), folder.join(item));
            if src.exists() && !dst.exists() {
                if let Err(e) = copy_tree(&src, &dst) {
                    hivetty_core::logln!("copying {}: {e}", src.display());
                }
            }
        }
    }
    match_look(tool, &folder);
    list.push(account.clone());
    save_list(app, tool, &list)?;
    let (app2, tool2) = (app.clone(), tool.to_string());
    std::thread::spawn(move || install_hooks(&app2, &tool2, &folder));
    Ok(account)
}

/// Remove an account from Hivetty. Its folder is deleted only when Hivetty created it and
/// `delete_files` is set.
pub fn remove(app: &AppHandle, tool: &str, id: &str, delete_files: bool) -> Result<(), String> {
    let st = app.state::<AppState>();
    let cfg = st.config.lock().config.accounts.clone();
    let mut list = cfg.list(tool).to_vec();
    let Some(pos) = list.iter().position(|a| a.id == id) else { return Err("no such account".into()) };
    let a = list.remove(pos);
    save_list(app, tool, &list)?;
    if cfg.default_for(tool) == Some(id) {
        crate::config::set(app, &["accounts".into(), format!("default_{tool}")], None)?;
    }
    {
        let mut m = st.model.lock();
        for w in &mut m.workspaces {
            if w.accounts.get(tool).is_some_and(|x| x == id) {
                w.accounts.remove(tool);
            }
        }
    }
    emit_state(app);
    if delete_files && a.dir.is_none() {
        let dir = dir_of(tool, &a);
        // only ever inside Hivetty's own accounts folder
        if dir.starts_with(managed_root()) && dir.is_dir() {
            std::fs::remove_dir_all(&dir).map_err(|e| format!("deleting {}: {e}", dir.display()))?;
        }
    }
    Ok(())
}

pub fn set_default(app: &AppHandle, tool: &str, id: &str) -> Result<(), String> {
    let value = (id != DEFAULT_ACCOUNT).then(|| Value::String(id.to_string()));
    crate::config::set(app, &["accounts".into(), format!("default_{tool}")], value).map(|_| ())
}

/// Workspace override; None or "inherit" clears it (back to the settings default).
pub fn set_workspace(app: &AppHandle, ws: WorkspaceId, tool: &str, id: Option<String>) -> Result<(), String> {
    if !ACCOUNT_TOOLS.contains(&tool) {
        return Err(format!("unknown tool {tool}"));
    }
    let st = app.state::<AppState>();
    {
        let mut m = st.model.lock();
        let i = m.ws_index(ws).ok_or("no workspace")?;
        match id.filter(|i| i != "inherit") {
            Some(id) => m.workspaces[i].accounts.insert(tool.to_string(), id),
            None => m.workspaces[i].accounts.remove(tool),
        };
    }
    // before anything else, so the very next command in an open terminal already uses it
    write_env_file(app, ws);
    emit_state(app);
    Ok(())
}

/// Open a workspace that runs the tool's sign-in with this account's folder.
pub fn sign_in(app: &AppHandle, tool: &str, id: &str) -> Result<(), String> {
    let st = app.state::<AppState>();
    let name = if id == DEFAULT_ACCOUNT {
        format!("{} login", label(tool))
    } else {
        st.config.lock().config.accounts.list(tool).iter().find(|a| a.id == id).map(|a| a.name.clone()).ok_or("no such account")?
    };
    if id != DEFAULT_ACCOUNT {
        if let Some(a) = st.config.lock().config.accounts.list(tool).iter().find(|a| a.id == id) {
            let dir = dir_of(tool, a);
            let _ = std::fs::create_dir_all(&dir);
            match_look(tool, &dir);
            // Claude's first-run setup writes its theme pick during sign-in; put the main
            // login's theme back once it does (Claude reloads its settings live).
            let tool = tool.to_string();
            std::thread::Builder::new()
                .name("account-look".into())
                .spawn(move || {
                    for _ in 0..300 {
                        std::thread::sleep(std::time::Duration::from_secs(2));
                        match_look(&tool, &dir);
                    }
                })
                .ok();
        }
    }
    let command = if tool == "codex" { "codex login" } else { "claude" };
    let kind = st.terminal_kind(None, None, Some(command.to_string()));
    let (ws, pane) = {
        let mut m = st.model.lock();
        let (ws, pane) = m.new_workspace(Some(format!("Sign in: {name}")), kind);
        let i = m.ws_index(ws).expect("just created");
        m.workspaces[i].accounts.insert(tool.to_string(), id.to_string());
        (ws, pane)
    };
    let _ = ws;
    crate::app::start_pane(app, pane).map_err(|e| e.to_string())?;
    emit_state(app);
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn slugs() {
        assert_eq!(slug("Work Account"), "work-account");
        assert_eq!(slug("  ##  "), "account");
        assert_eq!(slug("Default"), "account");
        assert_eq!(slug("Client: Acme!"), "client-acme");
    }

    #[test]
    fn jwt() {
        use base64::Engine;
        let p = base64::engine::general_purpose::URL_SAFE_NO_PAD.encode(r#"{"email":"a@b.c"}"#);
        assert_eq!(jwt_email(&format!("x.{p}.y")).as_deref(), Some("a@b.c"));
        assert_eq!(jwt_email("garbage"), None);
    }

    #[test]
    fn effective_account() {
        let cfg = hivetty_core::config::AccountsConfig {
            claude: vec![Account { id: "work".into(), name: "Work".into(), dir: None }],
            default_claude: Some("work".into()),
            ..Default::default()
        };
        assert_eq!(cfg.effective("claude", None).map(|a| a.id.as_str()), Some("work"));
        assert_eq!(cfg.effective("claude", Some("default")), None);
        assert_eq!(cfg.effective("claude", Some("gone")), None);
        assert_eq!(cfg.effective("codex", None), None);
    }
}

/// Every account's config folder, `(tool, id, display name, folder)`, the tool's own login first.
/// Cheap (no sign-in check), for the usage indexer.
pub fn account_dirs(app: &AppHandle) -> Vec<(String, String, String, PathBuf)> {
    let cfg = app.state::<AppState>().config.lock().config.accounts.clone();
    let mut out = Vec::new();
    for tool in ACCOUNT_TOOLS {
        out.push((tool.to_string(), DEFAULT_ACCOUNT.to_string(), format!("{} login", label(tool)), default_dir(tool)));
        for a in cfg.list(tool) {
            out.push((tool.to_string(), a.id.clone(), a.name.clone(), dir_of(tool, a)));
        }
    }
    out
}
