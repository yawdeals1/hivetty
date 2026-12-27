//! Who may do what over the pipe. A caller is the pane it runs in (known from the pane's job
//! object or its token) or a program outside Hivetty. A pane may drive its own workspace and the
//! workspaces it created. Anything else, and anything that answers a permission prompt, changes
//! settings or imports cookies, waits for a click in the window.

use crate::app::AppState;
use hivetty_core::layout::PaneId;
use hivetty_core::model::{Model, WorkspaceId};
use hivetty_core::protocol::codes;
use parking_lot::Mutex;
use serde::Serialize;
use serde_json::{json, Value};
use std::collections::HashMap;
use std::time::{Duration, Instant};
use tauri::{AppHandle, Emitter, Manager};
use tokio::sync::oneshot;
use uuid::Uuid;

type Error = (i64, String);

/// How long a program waits for the click.
pub const WAIT: Duration = Duration::from_secs(120);
/// "Remember" for programs outside Hivetty, which can't be told apart.
const OUTSIDE_GRANT: Duration = Duration::from_secs(600);
/// After "Deny", the same request is refused without asking again for this long.
const QUIET: Duration = Duration::from_secs(30);
const MAX_PROMPTS: usize = 8;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Caller {
    Pane(PaneId),
    Outside,
}

/// Something that needs a click.
#[derive(Debug, Clone, PartialEq)]
pub struct Ask {
    /// Identifies this need within one call, so it is asked once.
    pub key: String,
    pub action: String,
    pub detail: Option<String>,
    /// Workspace that "remember" opens up to the caller. None: ask every time.
    pub grant: Option<WorkspaceId>,
}

#[derive(Debug, Clone, Serialize)]
pub struct Prompt {
    pub id: String,
    pub who: String,
    pub action: String,
    pub detail: Option<String>,
    pub remember: Option<&'static str>,
}

struct Open {
    prompt: Prompt,
    tx: oneshot::Sender<bool>,
    caller: Caller,
    ask: Ask,
}

#[derive(Default)]
pub struct Access {
    open: Mutex<Vec<Open>>,
    grants: Mutex<HashMap<(Caller, WorkspaceId), Option<Instant>>>,
    denied: Mutex<HashMap<(Caller, String), Instant>>,
    /// Workspace -> the workspace whose pane created it.
    parents: Mutex<HashMap<WorkspaceId, WorkspaceId>>,
}

/// What a method touches.
#[derive(Debug, PartialEq, Eq, Clone, Copy)]
enum Rule {
    /// Reads metadata, or creates something new.
    Free,
    /// Reports about the pane it is sent from.
    OwnPane,
    Pane,
    /// Types into a pane.
    Type,
    Panes,
    Surface,
    Workspace,
    Browser,
    BrowserOpen,
    /// Always needs a click.
    Click,
    /// Only possible in the window.
    Never,
}

fn rule(method: &str) -> Option<Rule> {
    Some(match method {
        "ping" | "state" | "list" | "notify" | "open" | "usage" | "usage.history" | "routing" | "diff" | "loc" | "record.list" | "worktree.new" | "worktree.state" | "template.list"
        | "template.apply" | "workspace.new" | "workspace.ssh" | "workspace.select" | "pane.focus" | "pane.focus_dir" | "tmux.state" | "tmux.wait" | "notifications.list"
        | "notifications.clear" | "notifications.jump" | "config.get" | "config.reload" | "update.status" | "update.check" | "session.save" | "browser.profiles" | "commands.list" => Rule::Free,
        "agent.session" | "agent.status" | "agent.permission" => Rule::OwnPane,
        "pane.send" | "pane.drop" | "commands.run" => Rule::Type,
        "pane.split" | "pane.close" | "pane.read" | "pane.title" | "pane.resize" | "pane.upload" | "layout.equalize" | "record.start" | "record.stop" | "diff.open" => Rule::Pane,
        "broadcast" => Rule::Panes,
        "surface.rename" | "surface.select" | "surface.close" => Rule::Surface,
        "surface.new" | "workspace.rename" | "workspace.close" | "worktree.remove" => Rule::Workspace,
        "browser.open" => Rule::BrowserOpen,
        "browser.navigate" | "browser.back" | "browser.forward" | "browser.reload" | "browser.snapshot" | "browser.click" | "browser.fill" | "browser.type" | "browser.press" | "browser.eval"
        | "browser.text" | "browser.url" | "browser.console" | "browser.network" | "browser.screenshot" | "browser.wait" | "browser.devtools" => Rule::Browser,
        "config.set" | "browser.import" | "update.install" | "host.stop" | "host.kill" => Rule::Click,
        "agent.answer" => Rule::Never,
        _ => return None,
    })
}

fn verb(method: &str) -> &'static str {
    match method {
        "pane.send" | "broadcast" => "type into",
        "pane.drop" => "paste file paths into",
        "commands.run" => "run a project command in",
        "pane.split" => "open a pane in",
        "pane.close" | "surface.close" | "workspace.close" => "close",
        "pane.read" => "read the screen of",
        "pane.upload" => "upload files through",
        "record.start" | "record.stop" => "record",
        "worktree.remove" => "delete the worktree of",
        "surface.new" => "open a tab in",
        m if m.starts_with("browser.") => "control the browser in",
        _ => "change",
    }
}

/// The caller, from the process on the other end of the pipe. Job membership comes from Windows
/// and can't be faked, so it wins over the token, which covers WSL and detached processes.
pub fn identify(app: &AppHandle, pid: Option<u32>, token: Option<&str>) -> Caller {
    let st = app.state::<AppState>();
    let by_job = pid.and_then(|pid| st.ptys.process_roots().into_iter().find(|(_, pids)| pids.contains(&pid)).map(|(p, _)| p));
    let pane = by_job.or_else(|| token.and_then(|t| hivetty_core::auth::pane_of(crate::keys::key(), t)));
    match pane.filter(|p| st.model.lock().panes.contains_key(p)) {
        Some(p) => Caller::Pane(p),
        None => Caller::Outside,
    }
}

/// Is `target` the caller's workspace, or one made (directly or not) from it?
fn reaches(parents: &HashMap<WorkspaceId, WorkspaceId>, from: WorkspaceId, target: WorkspaceId) -> bool {
    let mut at = target;
    for _ in 0..64 {
        if at == from {
            return true;
        }
        match parents.get(&at) {
            Some(p) => at = *p,
            None => return false,
        }
    }
    false
}

fn pane_name(m: &Model, pane: PaneId) -> String {
    let ws = m.workspace_of(pane).map(|w| w.name.clone()).unwrap_or_default();
    let title = m.panes.get(&pane).and_then(|p| p.title.clone().or_else(|| p.cwd.clone())).unwrap_or_else(|| "terminal".into());
    hivetty_core::approval::visible(&format!("{ws} › {}", hivetty_core::hooks::truncate(&title, 60)))
}

/// What the call would send or change, shown in the prompt.
fn detail(method: &str, params: &Value) -> Option<String> {
    let text = match method {
        "pane.send" => format!("{}{}", params["text"].as_str().unwrap_or(""), if params["enter"] == true { " ⏎" } else { "" }),
        "broadcast" => params["text"].as_str().unwrap_or("").to_string(),
        "commands.run" => params["name"].as_str().unwrap_or("").to_string(),
        "browser.eval" => params["expr"].as_str().unwrap_or("").to_string(),
        "browser.open" | "browser.navigate" => params["url"].as_str().unwrap_or("").to_string(),
        "pane.drop" | "pane.upload" => params["paths"].as_array().into_iter().flatten().filter_map(Value::as_str).collect::<Vec<_>>().join("\n"),
        "pane.split" | "surface.new" => params["command"].as_str().or(params["url"].as_str()).unwrap_or("").to_string(),
        "record.start" => params["out"].as_str().unwrap_or("").to_string(),
        _ => String::new(),
    };
    let text = hivetty_core::approval::visible(&text);
    let n = text.chars().count();
    let cut: String = text.chars().take(4000).collect();
    (!text.is_empty()).then(|| if n > 4000 { format!("{cut}\n… and {} more characters", n - 4000) } else { cut })
}

fn uuid_param(params: &Value, key: &str) -> Option<Uuid> {
    params[key].as_str().and_then(|s| Uuid::parse_str(s).ok())
}

/// May `caller` do this? `Ok(None)`: yes. `Ok(Some(ask))`: after a click. The panes and
/// workspaces a call leaves to a default are filled into `params`, so what was checked is what
/// runs. `done`: keys the user has already allowed for this call.
pub fn check(app: &AppHandle, caller: Caller, method: &str, params: &mut Value, done: &[String]) -> Result<Option<Ask>, Error> {
    let st = app.state::<AppState>();
    let rule = rule(method).ok_or_else(|| (codes::METHOD_NOT_FOUND, format!("unknown method: {method}")))?;
    if !params.is_object() {
        *params = json!({});
    }
    let mut panes: Vec<PaneId> = Vec::new();
    let mut spaces: Vec<WorkspaceId> = Vec::new();
    match rule {
        Rule::Free => return Ok(None),
        Rule::Never => return Err((codes::DENIED, "permission prompts can only be answered in the Hivetty window".into())),
        Rule::OwnPane => {
            let own = match caller {
                Caller::Pane(p) => Some(p),
                Caller::Outside => None,
            };
            let target = uuid_param(params, "pane").or(own).ok_or((codes::INVALID_PARAMS, "pane required".to_string()))?;
            if own.is_some_and(|p| p != target) {
                return Err((codes::DENIED, "a pane can only report about itself".into()));
            }
            // Shells from before tokens existed still report, but nobody unknown may hide a prompt.
            if own.is_none() && method == "agent.status" && params["state"] != "waiting" && crate::agents::is_waiting(app, target) {
                return Err((codes::DENIED, "unknown caller".into()));
            }
            params["pane"] = json!(target);
            return Ok(None);
        }
        Rule::Click => {
            if method == "browser.import" {
                if let Some(p) = crate::app::find_browser_pane(app, uuid_param(params, "pane")) {
                    params["pane"] = json!(p);
                }
            }
            let what = match method {
                "config.set" => {
                    let key = params["key"].as_str().unwrap_or("");
                    let v = if params["remove"] == true { "(default)".into() } else { params["value"].to_string() };
                    ("change a Hivetty setting".to_string(), Some(format!("{key} = {v}")))
                }
                "browser.import" => {
                    let sites: Vec<&str> = params["domains"].as_array().into_iter().flatten().filter_map(Value::as_str).collect();
                    let sites = if sites.is_empty() { "all sites".to_string() } else { sites.join(", ") };
                    let kinds = [("cookies", "cookies (your sign-ins)"), ("history", "history")].iter().filter(|(k, _)| params[*k] != json!(false)).map(|(_, n)| *n).collect::<Vec<_>>().join(" and ");
                    (format!("import {kinds} from another browser"), Some(format!("Profile: {}\nSites: {sites}", params["profile"].as_str().unwrap_or("?"))))
                }
                "update.install" => ("install the available update and restart Hivetty".to_string(), None),
                "host.kill" => ("end a shell kept running in the background".to_string(), params["pane"].as_str().map(str::to_string)),
                _ => ("stop the session host, ending every shell it holds".to_string(), None),
            };
            let key = format!("click:{method}");
            let detail = what.1.map(|d| hivetty_core::approval::visible(&d));
            return Ok((!done.contains(&key)).then_some(Ask { key, action: what.0, detail, grant: None }));
        }
        Rule::Pane | Rule::Type => {
            let focused = st.model.lock().focused_pane();
            let p = match params.get("pane").filter(|v| !v.is_null()) {
                Some(_) => uuid_param(params, "pane"),
                None => focused,
            };
            let p = p.filter(|p| st.model.lock().panes.contains_key(p)).ok_or((codes::NOT_FOUND, "pane not found".to_string()))?;
            params["pane"] = json!(p);
            panes.push(p);
        }
        Rule::Panes => panes.extend(params["panes"].as_array().into_iter().flatten().filter_map(|v| Uuid::parse_str(v.as_str()?).ok())),
        Rule::Browser => match crate::app::find_browser_pane(app, uuid_param(params, "pane")) {
            Some(p) => {
                params["pane"] = json!(p);
                panes.push(p);
            }
            // nothing to control: let the call report that
            None => return Ok(None),
        },
        Rule::BrowserOpen => {
            let own = match caller {
                Caller::Pane(p) => Some(p),
                Caller::Outside => None,
            };
            if let Some(p) = uuid_param(params, "pane") {
                panes.push(p);
            } else if let Some(p) = uuid_param(params, "near").or(own).or_else(|| st.model.lock().focused_pane()) {
                params["near"] = json!(p);
                panes.push(p);
            }
        }
        Rule::Surface => {
            let id = uuid_param(params, "surface").ok_or((codes::INVALID_PARAMS, "surface required".to_string()))?;
            let m = st.model.lock();
            spaces.push(m.workspaces.iter().find(|w| w.surfaces.iter().any(|s| s.id == id)).map(|w| w.id).ok_or((codes::NOT_FOUND, "tab not found".to_string()))?);
        }
        Rule::Workspace => {
            let ws = crate::rpc::resolve_ws(&st, params["workspace"].as_str())?;
            params["workspace"] = json!(ws);
            spaces.push(ws);
        }
    }

    let types = matches!(rule, Rule::Type | Rule::Panes);
    for &p in &panes {
        // Typing into a pane that shows a permission prompt answers it.
        let key = format!("waiting:{p}");
        if types && !done.contains(&key) && crate::agents::is_waiting(app, p) {
            let name = pane_name(&st.model.lock(), p);
            return Ok(Some(Ask { key, action: format!("type into “{name}” while its agent is asking for permission (this can answer the prompt)"), detail: detail(method, params), grant: None }));
        }
    }
    let m = st.model.lock();
    let own_ws = match caller {
        Caller::Pane(p) => m.workspace_of(p).map(|w| w.id),
        Caller::Outside => None,
    };
    let targets = panes.iter().filter_map(|p| Some((m.workspace_of(*p)?.id, pane_name(&m, *p)))).chain(spaces.iter().map(|w| (*w, m.ws_index(*w).map(|i| m.workspaces[i].name.clone()).unwrap_or_default())));
    for (ws, name) in targets {
        let key = format!("ws:{ws}");
        let granted = matches!(st.access.grants.lock().get(&(caller, ws)), Some(until) if until.is_none_or(|t| t > Instant::now()));
        if done.contains(&key) || granted || own_ws.is_some_and(|o| reaches(&st.access.parents.lock(), o, ws)) {
            continue;
        }
        return Ok(Some(Ask { key, action: format!("{} “{}”", verb(method), hivetty_core::approval::visible(&name)), detail: detail(method, params), grant: Some(ws) }));
    }
    Ok(None)
}

/// Remember which workspace a new one was made from.
pub fn created(app: &AppHandle, caller: Caller, result: &Value) {
    let (Caller::Pane(p), Some(ws)) = (caller, uuid_param(result, "workspace")) else { return };
    let st = app.state::<AppState>();
    let from = st.model.lock().workspace_of(p).map(|w| w.id);
    if let Some(from) = from.filter(|f| *f != ws) {
        st.access.parents.lock().insert(ws, from);
    }
}

pub fn is_creation(method: &str) -> bool {
    matches!(method, "workspace.new" | "workspace.ssh" | "template.apply" | "worktree.new")
}

/// Ask the user. The receiver gets true for "allow"; dropping it without [`cancel`] leaves the
/// prompt up.
pub fn open(app: &AppHandle, caller: Caller, ask: Ask) -> Result<(String, oneshot::Receiver<bool>), Error> {
    let st = app.state::<AppState>();
    if st.access.denied.lock().get(&(caller, ask.key.clone())).is_some_and(|t| t.elapsed() < QUIET) {
        return Err((codes::DENIED, "declined in Hivetty a moment ago".into()));
    }
    let who = match caller {
        Caller::Pane(p) => {
            let m = st.model.lock();
            let agent = m.panes.get(&p).and_then(|p| p.status.as_ref().map(|s| s.agent.clone()).or_else(|| p.agent.as_ref().map(|a| a.agent.clone())));
            let agent = agent.and_then(|a| hivetty_core::hooks::Agent::from_id(&a)).map(|a| a.label()).unwrap_or("A program");
            format!("{agent} in “{}”", pane_name(&m, p))
        }
        Caller::Outside => "A program outside Hivetty".into(),
    };
    let remember = ask.grant.map(|_| if caller == Caller::Outside { "Allow for 10 minutes" } else { "Allow until its pane closes" });
    let id = Uuid::new_v4().to_string();
    let (tx, rx) = oneshot::channel();
    {
        let mut open = st.access.open.lock();
        if open.len() >= MAX_PROMPTS {
            return Err((codes::DENIED, "too many requests are waiting in Hivetty".into()));
        }
        open.push(Open { prompt: Prompt { id: id.clone(), who, action: ask.action.clone(), detail: ask.detail.clone(), remember }, tx, caller, ask });
    }
    changed(app);
    if !st.focused.load(std::sync::atomic::Ordering::Relaxed) {
        if let Some(w) = app.get_window("main") {
            std::thread::spawn(move || w.request_user_attention(Some(tauri::UserAttentionType::Critical)));
        }
    }
    Ok((id, rx))
}

fn changed(app: &AppHandle) {
    let _ = app.emit("access-prompts", list(app));
}

pub fn list(app: &AppHandle) -> Vec<Prompt> {
    app.state::<AppState>().access.open.lock().iter().map(|o| o.prompt.clone()).collect()
}

/// The caller went away or waited too long.
pub fn cancel(app: &AppHandle, id: &str) {
    app.state::<AppState>().access.open.lock().retain(|o| o.prompt.id != id);
    changed(app);
}

pub fn answer(app: &AppHandle, id: &str, choice: &str) {
    let st = app.state::<AppState>();
    let o = {
        let mut open = st.access.open.lock();
        let Some(i) = open.iter().position(|o| o.prompt.id == id) else { return };
        open.remove(i)
    };
    let allow = matches!(choice, "once" | "remember");
    if let (true, Some(ws)) = (choice == "remember", o.ask.grant) {
        let until = (o.caller == Caller::Outside).then(|| Instant::now() + OUTSIDE_GRANT);
        st.access.grants.lock().insert((o.caller, ws), until);
    }
    if !allow {
        st.access.denied.lock().insert((o.caller, o.ask.key), Instant::now());
    }
    let _ = o.tx.send(allow);
    changed(app);
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Every method the server answers has a rule; a new one is refused until it gets one.
    #[test]
    fn every_method_has_a_rule() {
        let src = include_str!("rpc.rs");
        let body = &src[src.find("pub fn dispatch(").unwrap()..src.find("fn browser_rpc(").unwrap()];
        let mut n = 0;
        for line in body.lines().filter(|l| l.starts_with("        \"") && l.contains("=>")) {
            for m in line.split("=>").next().unwrap().split('|') {
                let m = m.trim().trim_matches('"');
                assert!(rule(m).is_some(), "{m} has no access rule");
                n += 1;
            }
        }
        assert!(n > 50, "found only {n} methods");
        assert_eq!(rule("pane.explode"), None);
    }

    #[test]
    fn sensitive_methods() {
        assert_eq!(rule("agent.answer"), Some(Rule::Never));
        for m in ["config.set", "browser.import", "update.install", "host.stop"] {
            assert_eq!(rule(m), Some(Rule::Click), "{m}");
        }
        for m in ["pane.send", "commands.run"] {
            assert_eq!(rule(m), Some(Rule::Type), "{m}");
        }
    }

    #[test]
    fn a_workspace_reaches_what_it_made() {
        let [a, b, c, d] = [0; 4].map(|_| Uuid::new_v4());
        let parents = HashMap::from([(b, a), (c, b)]);
        assert!(reaches(&parents, a, a) && reaches(&parents, a, c));
        assert!(!reaches(&parents, b, a) && !reaches(&parents, a, d));
        // a damaged chain can't loop forever
        assert!(!reaches(&HashMap::from([(a, b), (b, a)]), d, a));
    }

    #[test]
    fn details_show_what_is_typed() {
        assert_eq!(detail("pane.send", &json!({ "text": "rm -rf x\x1b", "enter": true })).unwrap(), "rm -rf x\\u{1b} ⏎");
        assert!(detail("pane.send", &json!({ "text": "x".repeat(5000) })).unwrap().ends_with("1000 more characters"));
        assert_eq!(detail("pane.read", &json!({})), None);
    }
}
