//! Claude Code's `PermissionRequest` hook: what is being asked, shown exactly, and the decision
//! sent back. A decision belongs to one request, so it can never answer a different prompt.

use serde::{Deserialize, Serialize};
use serde_json::{json, Value};

/// Longest text kept in the app state (sent to the UI on every change). The full text is
/// fetched separately when it is longer.
pub const PREVIEW: usize = 4000;

/// A permission an agent is asking for right now.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct ToolRequest {
    pub id: String,
    /// "Bash", "Edit", "mcp__server__tool", ...
    pub tool: String,
    /// File the tool changes.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub target: Option<String>,
    /// "command" | "diff" | "text"
    pub kind: String,
    /// The command, the change (lines start with '+', '-' or ' ') or the raw input.
    pub text: String,
    /// `text` is only the beginning.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub truncated: bool,
    /// The agent's own one-line description. A claim, not a fact.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub note: Option<String>,
    /// Other inputs that change what the tool does.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub fields: Vec<(String, String)>,
    /// What "Always" would grant, in words. None: the agent offers no such option.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub always: Option<String>,
}

/// Tools whose prompt is a question or a plan, not a yes/no: answered in the terminal.
pub fn needs_terminal(tool: &str) -> bool {
    matches!(tool, "AskUserQuestion" | "ExitPlanMode")
}

/// Make characters that could disguise the text visible: control characters, bidirectional
/// overrides and zero-width characters.
pub fn visible(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    for c in s.replace("\r\n", "\n").chars() {
        match c {
            '\n' | '\t' => out.push(c),
            c if c.is_control() || matches!(c, '\u{200b}'..='\u{200f}' | '\u{202a}'..='\u{202e}' | '\u{2060}'..='\u{2069}' | '\u{feff}') => {
                out.push_str(&format!("\\u{{{:x}}}", c as u32));
            }
            c => out.push(c),
        }
    }
    out
}

fn diff(old: &str, new: &str) -> String {
    let (a, b): (Vec<&str>, Vec<&str>) = (old.lines().collect(), new.lines().collect());
    let head = a.iter().zip(&b).take_while(|(x, y)| x == y).count();
    let tail = a[head..].iter().rev().zip(b[head..].iter().rev()).take_while(|(x, y)| x == y).count();
    let mut out = String::new();
    let mut put = |sign: char, lines: &[&str]| lines.iter().for_each(|l| out.push_str(&format!("{sign}{l}\n")));
    put(' ', &a[..head]);
    put('-', &a[head..a.len() - tail]);
    put('+', &b[head..b.len() - tail]);
    put(' ', &a[a.len() - tail..]);
    out
}

fn plain(v: &Value) -> String {
    v.as_str().map(str::to_string).unwrap_or_else(|| v.to_string())
}

/// Describe a `PermissionRequest` payload in full (never truncated).
pub fn describe(id: &str, payload: &Value) -> Option<ToolRequest> {
    let tool = payload.get("tool_name")?.as_str()?.to_string();
    let empty = json!({});
    let input = payload.get("tool_input").unwrap_or(&empty);
    let s = |k: &str| input.get(k).and_then(Value::as_str);
    let (kind, target, text, shown): (&str, Option<&str>, String, &[&str]) = match tool.as_str() {
        "Bash" | "PowerShell" | "Monitor" if s("command").is_some() => ("command", None, s("command")?.to_string(), &["command", "description"]),
        "Edit" if s("file_path").is_some() => ("diff", s("file_path"), diff(s("old_string").unwrap_or(""), s("new_string").unwrap_or("")), &["file_path", "old_string", "new_string"]),
        "Write" if s("file_path").is_some() => ("diff", s("file_path"), diff("", s("content").unwrap_or("")), &["file_path", "content"]),
        _ => ("text", None, serde_json::to_string_pretty(input).unwrap_or_default(), &[]),
    };
    let fields = if kind == "text" {
        Vec::new()
    } else {
        input.as_object().into_iter().flatten().filter(|(k, v)| !shown.contains(&k.as_str()) && !v.is_null() && **v != json!(false)).map(|(k, v)| (visible(k), visible(&plain(v)))).collect()
    };
    Some(ToolRequest {
        id: id.to_string(),
        kind: kind.into(),
        target: target.map(visible),
        text: visible(&text),
        truncated: false,
        note: (kind == "command").then(|| s("description")).flatten().map(visible),
        fields,
        always: always_label(payload),
        tool: visible(&tool),
    })
}

/// The request as kept in the app state: long text cut to [`PREVIEW`].
pub fn preview(mut r: ToolRequest) -> ToolRequest {
    if let Some((i, _)) = r.text.char_indices().nth(PREVIEW) {
        r.text.truncate(i);
        r.truncated = true;
    }
    r
}

/// The suggested permission updates "Always" applies: only ones that widen access in a way we can
/// put into words. Never a mode that stops asking altogether.
pub fn always_updates(payload: &Value) -> Vec<Value> {
    let list = payload.get("permission_suggestions").and_then(Value::as_array).cloned().unwrap_or_default();
    list.into_iter()
        .filter(|u| match u["type"].as_str() {
            Some("addRules") => u["behavior"] == "allow" && u["rules"].as_array().is_some_and(|r| !r.is_empty()),
            Some("addDirectories") => u["directories"].as_array().is_some_and(|d| !d.is_empty()),
            Some("setMode") => u["mode"] == "acceptEdits",
            _ => false,
        })
        .collect()
}

fn always_label(payload: &Value) -> Option<String> {
    let parts: Vec<String> = always_updates(payload)
        .iter()
        .map(|u| {
            let place = match u["destination"].as_str() {
                Some("session") => "for this session",
                Some("localSettings") => "in this project (your settings)",
                Some("projectSettings") => "in this project (shared settings)",
                Some("userSettings") => "in every project",
                _ => "from now on",
            };
            let what = match u["type"].as_str() {
                Some("addRules") => {
                    let rules: Vec<String> = u["rules"].as_array().into_iter().flatten().map(|r| match r["ruleContent"].as_str() {
                        Some(c) => format!("{}({c})", r["toolName"].as_str().unwrap_or("?")),
                        None => format!("every use of {}", r["toolName"].as_str().unwrap_or("?")),
                    }).collect();
                    format!("allow {}", rules.join(", "))
                }
                Some("addDirectories") => format!("allow access to {}", u["directories"].as_array().into_iter().flatten().map(plain).collect::<Vec<_>>().join(", ")),
                _ => "accept all file edits".to_string(),
            };
            visible(&format!("{what} {place}"))
        })
        .collect();
    (!parts.is_empty()).then(|| parts.join("; "))
}

/// The hook's stdout for `choice` ("allow" | "always" | "deny").
pub fn decision(choice: &str, payload: &Value) -> Option<Value> {
    let d = match choice {
        "allow" => json!({ "behavior": "allow" }),
        "always" => {
            let updates = always_updates(payload);
            if updates.is_empty() {
                return None;
            }
            json!({ "behavior": "allow", "updatedPermissions": updates })
        }
        "deny" => json!({ "behavior": "deny", "message": "The user denied this in Hivetty." }),
        _ => return None,
    };
    Some(json!({ "hookSpecificOutput": { "hookEventName": "PermissionRequest", "decision": d } }))
}

/// One line for a notification (secrets masked: Windows keeps it), and whether it shows everything
/// there is to approve.
pub fn summary(r: &ToolRequest) -> (String, bool) {
    let line = match (r.kind.as_str(), &r.target) {
        ("command", _) => format!("Wants to run: {}", r.text),
        (_, Some(t)) => format!("Wants to change {t}"),
        _ => format!("Wants to use {}", r.tool),
    };
    let short = crate::hooks::truncate(&line.split_whitespace().collect::<Vec<_>>().join(" "), 200);
    let safe = crate::redact::redact(&short);
    let whole = r.kind == "command" && !r.truncated && r.fields.is_empty() && safe == line;
    (safe, whole)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn bash(cmd: &str) -> Value {
        json!({ "tool_name": "Bash", "tool_input": { "command": cmd, "description": "List files", "run_in_background": false } })
    }

    #[test]
    fn commands_are_shown_exactly() {
        let r = describe("1", &bash("ls -la\nrm x")).unwrap();
        assert_eq!((r.kind.as_str(), r.text.as_str(), r.note.as_deref()), ("command", "ls -la\nrm x", Some("List files")));
        assert!(r.fields.is_empty() && r.always.is_none());
        // inputs that change what runs are never hidden
        let mut p = bash("ls");
        p["tool_input"]["dangerouslyDisableSandbox"] = json!(true);
        assert_eq!(describe("1", &p).unwrap().fields, vec![("dangerouslyDisableSandbox".to_string(), "true".to_string())]);
        // nor are characters that disguise text
        assert_eq!(describe("1", &bash("a\u{202e}b\x1b[2K")).unwrap().text, "a\\u{202e}b\\u{1b}[2K");
    }

    #[test]
    fn edits_are_diffs() {
        let p = json!({ "tool_name": "Edit", "tool_input": { "file_path": "a.rs", "old_string": "x\nold\ny", "new_string": "x\nnew\nmore\ny", "replace_all": true } });
        let r = describe("1", &p).unwrap();
        assert_eq!(r.text, " x\n-old\n+new\n+more\n y\n");
        assert_eq!(r.target.as_deref(), Some("a.rs"));
        assert_eq!(r.fields[0].0, "replace_all");
        let w = describe("1", &json!({ "tool_name": "Write", "tool_input": { "file_path": "b", "content": "1\n2" } })).unwrap();
        assert_eq!(w.text, "+1\n+2\n");
        let m = describe("1", &json!({ "tool_name": "mcp__x__y", "tool_input": { "q": 1 } })).unwrap();
        assert_eq!((m.kind.as_str(), m.text.contains("\"q\": 1")), ("text", true));
    }

    #[test]
    fn always_uses_only_what_the_agent_suggested() {
        let mut p = bash("npm test");
        assert_eq!(decision("always", &p), None);
        p["permission_suggestions"] = json!([
            { "type": "addRules", "rules": [{ "toolName": "Bash", "ruleContent": "npm test:*" }], "behavior": "allow", "destination": "localSettings" },
            { "type": "setMode", "mode": "bypassPermissions", "destination": "session" },
        ]);
        let d = decision("always", &p).unwrap();
        let ups = d["hookSpecificOutput"]["decision"]["updatedPermissions"].as_array().unwrap();
        assert_eq!(ups.len(), 1);
        assert_eq!(describe("1", &p).unwrap().always.as_deref(), Some("allow Bash(npm test:*) in this project (your settings)"));
        assert_eq!(decision("deny", &p).unwrap()["hookSpecificOutput"]["decision"]["behavior"], "deny");
        assert_eq!(decision("1", &p), None);
    }

    #[test]
    fn previews_and_summaries_say_when_they_are_partial() {
        let long = describe("1", &bash(&"é".repeat(PREVIEW + 5))).unwrap();
        let p = preview(long);
        assert!(p.truncated && p.text.chars().count() == PREVIEW && !summary(&p).1);
        assert_eq!(summary(&describe("1", &bash("git status")).unwrap()), ("Wants to run: git status".into(), true));
        assert!(!summary(&describe("1", &bash("a\nb")).unwrap()).1);
        let (s, whole) = summary(&describe("1", &bash("X_TOKEN=abc123 run")).unwrap());
        assert!(!s.contains("abc123") && !whole);
        assert!(needs_terminal("AskUserQuestion") && !needs_terminal("Bash"));
    }
}
