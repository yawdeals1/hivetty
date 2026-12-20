//! Workspace templates: a saved arrangement of tabs and splits (say, an agent on the left, a dev
//! server top right and a browser bottom right) that can be laid out again on any folder.
//!
//! Templates live in the user config (`templates`). Working directories are stored relative to
//! the folder the workspace was saved from, so the same template fits every project.

use crate::layout::{Axis, Node, PaneId};
use crate::model::{Model, Pane, PaneKind, Surface, Workspace, WorkspaceId};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use uuid::Uuid;

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct WorkspaceTemplate {
    /// Name shown in menus and the command palette.
    pub name: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub description: Option<String>,
    /// Tabs, left to right.
    pub tabs: Vec<TemplateTab>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct TemplateTab {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub title: Option<String>,
    pub layout: TemplateNode,
}

/// Which way a split divides its space.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "lowercase")]
pub enum SplitAxis {
    /// Side by side: `a` on the left, `b` on the right.
    Row,
    /// Stacked: `a` on top, `b` below.
    Column,
}

/// A split or a single pane.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(tag = "type", rename_all = "lowercase")]
pub enum TemplateNode {
    Split {
        axis: SplitAxis,
        /// Share of the space (0.05–0.95) given to `a`.
        #[serde(default = "half")]
        ratio: f32,
        a: Box<TemplateNode>,
        b: Box<TemplateNode>,
    },
    Terminal {
        /// Shell profile id. Unset: the default profile.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        profile: Option<String>,
        /// Folder relative to the one the template is applied to (or absolute). Unset: that folder.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        cwd: Option<String>,
        /// Command typed into the shell when it starts, e.g. "claude" or "pnpm dev".
        #[serde(default, skip_serializing_if = "Option::is_none")]
        command: Option<String>,
    },
    Browser {
        url: String,
    },
    /// The working-tree diff of the folder's repository.
    Diff {},
}

fn half() -> f32 {
    0.5
}

/// A template taken from a live workspace, with the pane each terminal/browser leaf came from
/// (in the order [`leaves`] visits them), so the UI can offer each pane's last command.
#[derive(Debug, Clone, Serialize)]
pub struct Captured {
    pub template: WorkspaceTemplate,
    pub panes: Vec<PaneId>,
    /// Folder that relative working directories were taken against.
    pub base: Option<String>,
}

fn norm(p: &str) -> String {
    p.replace('/', "\\").trim_end_matches('\\').to_ascii_lowercase()
}

/// `path` relative to `base` (None when it is `base` itself; unchanged when outside it).
pub fn relative(path: &str, base: Option<&str>) -> Option<String> {
    let Some(base) = base else { return Some(path.to_string()) };
    let (np, nb) = (norm(path), norm(base));
    if np == nb {
        return None;
    }
    if np.starts_with(&format!("{nb}\\")) {
        let rest = &path.replace('/', "\\")[nb.len() + 1..];
        return Some(rest.trim_end_matches('\\').to_string());
    }
    Some(path.to_string())
}

fn is_absolute(p: &str) -> bool {
    let b = p.as_bytes();
    (b.len() >= 2 && b[1] == b':') || p.starts_with('\\') || p.starts_with('/') || p.starts_with('~')
}

/// `rel` resolved against `folder`.
pub fn resolve(folder: &str, rel: Option<&str>) -> String {
    match rel.map(str::trim).filter(|r| !r.is_empty() && *r != ".") {
        None => folder.to_string(),
        Some(r) if is_absolute(r) => r.to_string(),
        Some(r) => format!("{}\\{}", folder.trim_end_matches(['\\', '/']), r.replace('/', "\\").trim_start_matches(".\\")),
    }
}

/// Snapshot workspace `ws` as a template. Media panes are left out.
pub fn capture(m: &Model, ws: WorkspaceId, name: &str) -> Option<Captured> {
    let w = m.workspaces.iter().find(|w| w.id == ws)?;
    let base = w.folder.clone().or_else(|| {
        w.surfaces.iter().flat_map(|s| s.root.panes()).filter_map(|p| m.panes.get(&p)).find_map(|p| match p.kind {
            PaneKind::Terminal { .. } => p.git.as_ref().map(|g| g.root.clone()).or_else(|| p.local_cwd.clone()),
            _ => None,
        })
    });
    let mut panes = Vec::new();
    let mut tabs = Vec::new();
    for s in &w.surfaces {
        if let Some(layout) = capture_node(m, &s.root, base.as_deref(), &mut panes) {
            tabs.push(TemplateTab { title: s.title.clone(), layout });
        }
    }
    if tabs.is_empty() {
        return None;
    }
    Some(Captured { template: WorkspaceTemplate { name: name.to_string(), description: None, tabs }, panes, base })
}

fn capture_node(m: &Model, n: &Node, base: Option<&str>, panes: &mut Vec<PaneId>) -> Option<TemplateNode> {
    match n {
        Node::Leaf { pane } => {
            let p = m.panes.get(pane)?;
            let node = match &p.kind {
                PaneKind::Terminal { profile, command, cwd } => {
                    let dir = p.local_cwd.clone().or_else(|| cwd.clone());
                    // A restored pane has lost its start command, but an agent pane still knows its agent.
                    let agent = p.agent.as_ref().map(|a| a.agent.as_str()).or(p.status.as_ref().map(|s| s.agent.as_str())).map(agent_command);
                    TemplateNode::Terminal { profile: Some(profile.clone()), cwd: dir.and_then(|d| relative(&d, base)), command: command.clone().or(agent) }
                }
                PaneKind::Browser { url } => TemplateNode::Browser { url: url.clone() },
                PaneKind::Diff { .. } => TemplateNode::Diff {},
                PaneKind::Media { .. } => return None,
            };
            if matches!(node, TemplateNode::Terminal { .. } | TemplateNode::Browser { .. }) {
                panes.push(*pane);
            }
            Some(node)
        }
        Node::Split { axis, ratio, a, b } => {
            let a = capture_node(m, a, base, panes);
            let b = capture_node(m, b, base, panes);
            match (a, b) {
                (Some(a), Some(b)) => Some(TemplateNode::Split {
                    axis: if *axis == Axis::Row { SplitAxis::Row } else { SplitAxis::Column },
                    ratio: (*ratio * 100.0).round() / 100.0,
                    a: Box::new(a),
                    b: Box::new(b),
                }),
                (one, other) => one.or(other),
            }
        }
    }
}

/// The program that starts an agent, from its hook id.
fn agent_command(id: &str) -> String {
    match id {
        "cursor" => "cursor-agent".into(),
        other => other.to_string(),
    }
}

/// Terminal and browser leaves in visiting order (the order of [`Captured::panes`]).
pub fn leaves(t: &WorkspaceTemplate) -> Vec<&TemplateNode> {
    fn walk<'a>(n: &'a TemplateNode, out: &mut Vec<&'a TemplateNode>) {
        match n {
            TemplateNode::Split { a, b, .. } => {
                walk(a, out);
                walk(b, out);
            }
            TemplateNode::Terminal { .. } | TemplateNode::Browser { .. } => out.push(n),
            TemplateNode::Diff {} => {}
        }
    }
    let mut out = Vec::new();
    for tab in &t.tabs {
        walk(&tab.layout, &mut out);
    }
    out
}

/// Lay `t` out as a new workspace on `folder` (made active). Returns the workspace and the
/// panes to start. `default_profile` fills in terminals without a profile.
pub fn instantiate(m: &mut Model, t: &WorkspaceTemplate, folder: &str, name: String, default_profile: &str) -> Option<(WorkspaceId, Vec<PaneId>)> {
    let mut created = Vec::new();
    let mut surfaces = Vec::new();
    for tab in &t.tabs {
        let root = build(m, &tab.layout, folder, default_profile, &mut created);
        let first = root.panes()[0];
        surfaces.push(Surface { id: Uuid::new_v4(), title: tab.title.clone().filter(|t| !t.trim().is_empty()), root, focused: first, zoomed: None });
    }
    let first = surfaces.first()?.id;
    let ws = Workspace {
        id: Uuid::new_v4(),
        name,
        description: None,
        color: None,
        active_surface: first,
        surfaces,
        remote: None,
        folder: Some(folder.to_string()),
        accounts: Default::default(),
        worktree: None,
        muted: false,
    };
    let id = ws.id;
    m.workspaces.push(ws);
    m.active_workspace = Some(id);
    Some((id, created))
}

fn build(m: &mut Model, n: &TemplateNode, folder: &str, default_profile: &str, created: &mut Vec<PaneId>) -> Node {
    let kind = match n {
        TemplateNode::Split { axis, ratio, a, b } => {
            let a = build(m, a, folder, default_profile, created);
            let b = build(m, b, folder, default_profile, created);
            let ratio = if ratio.is_finite() { ratio.clamp(0.05, 0.95) } else { 0.5 };
            return Node::Split { axis: if *axis == SplitAxis::Row { Axis::Row } else { Axis::Column }, ratio, a: Box::new(a), b: Box::new(b) };
        }
        TemplateNode::Terminal { profile, cwd, command } => PaneKind::Terminal {
            profile: profile.clone().filter(|p| !p.trim().is_empty()).unwrap_or_else(|| default_profile.to_string()),
            cwd: Some(resolve(folder, cwd.as_deref())),
            command: command.clone().filter(|c| !c.trim().is_empty()),
        },
        TemplateNode::Browser { url } => PaneKind::Browser { url: url.clone() },
        TemplateNode::Diff {} => PaneKind::Diff { root: folder.to_string() },
    };
    let p = Pane::new(kind);
    let id = p.id;
    m.panes.insert(id, p);
    created.push(id);
    Node::leaf(id)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::layout::Dir;

    fn term(cwd: &str, cmd: Option<&str>) -> PaneKind {
        PaneKind::Terminal { profile: "pwsh".into(), cwd: Some(cwd.into()), command: cmd.map(str::to_string) }
    }

    #[test]
    fn paths() {
        assert_eq!(relative(r"C:\dev\app", Some(r"C:\dev\app\")), None);
        assert_eq!(relative(r"C:\Dev\App\ui\src", Some(r"c:\dev\app")).as_deref(), Some(r"ui\src"));
        assert_eq!(relative(r"C:\other", Some(r"C:\dev\app")).as_deref(), Some(r"C:\other"));
        assert_eq!(relative(r"C:\dev\apple", Some(r"C:\dev\app")).as_deref(), Some(r"C:\dev\apple"));
        assert_eq!(resolve(r"D:\p\", None), r"D:\p\");
        assert_eq!(resolve(r"D:\p", Some("ui/src")), r"D:\p\ui\src");
        assert_eq!(resolve(r"D:\p", Some(r"C:\abs")), r"C:\abs");
        assert_eq!(resolve(r"D:\p", Some(".")), r"D:\p");
    }

    #[test]
    fn capture_then_instantiate_round_trips() {
        let mut m = Model::new();
        let (ws, agent) = m.new_workspace(Some("app".into()), term(r"C:\dev\app", Some("claude")));
        m.workspaces[0].folder = Some(r"C:\dev\app".into());
        let server = m.split(agent, Dir::Right, term(r"C:\dev\app\ui", None)).unwrap();
        let _browser = m.split(server, Dir::Down, PaneKind::Browser { url: "http://localhost:5173/".into() }).unwrap();
        m.new_surface(ws, PaneKind::Media { path: r"C:\x.png".into() });
        // a restored agent pane: no start command, but its agent session is known
        m.panes.get_mut(&server).unwrap().agent = Some(crate::model::AgentSession { agent: "codex".into(), session_id: "s".into() });
        let c = capture(&m, ws, "Agent + dev").unwrap();
        assert_eq!(c.base.as_deref(), Some(r"C:\dev\app"));
        // the media-only tab is dropped
        assert_eq!(c.template.tabs.len(), 1);
        assert_eq!(c.panes.len(), 3);
        assert_eq!(leaves(&c.template).len(), 3);
        let TemplateNode::Split { axis: SplitAxis::Row, b, .. } = &c.template.tabs[0].layout else { panic!() };
        let TemplateNode::Split { axis: SplitAxis::Column, a, .. } = &**b else { panic!() };
        assert_eq!(**a, TemplateNode::Terminal { profile: Some("pwsh".into()), cwd: Some("ui".into()), command: Some("codex".into()) });

        // JSON round trip (as stored in hivetty.json)
        let json = serde_json::to_string(&c.template).unwrap();
        let t: WorkspaceTemplate = serde_json::from_str(&json).unwrap();
        assert_eq!(t, c.template);

        let mut m2 = Model::new();
        let (ws2, panes) = instantiate(&mut m2, &t, r"D:\other", "other".into(), "cmd").unwrap();
        assert_eq!(panes.len(), 3);
        assert_eq!(m2.active_workspace, Some(ws2));
        let w = &m2.workspaces[0];
        assert_eq!(w.folder.as_deref(), Some(r"D:\other"));
        let kinds: Vec<_> = w.surfaces[0].root.panes().iter().map(|p| m2.panes[p].kind.clone()).collect();
        assert_eq!(kinds[0], PaneKind::Terminal { profile: "pwsh".into(), cwd: Some(r"D:\other".into()), command: Some("claude".into()) });
        assert_eq!(kinds[1], PaneKind::Terminal { profile: "pwsh".into(), cwd: Some(r"D:\other\ui".into()), command: Some("codex".into()) });
        assert_eq!(kinds[2], PaneKind::Browser { url: "http://localhost:5173/".into() });
    }

    #[test]
    fn hand_written_template() {
        let t: WorkspaceTemplate = serde_json::from_str(
            r#"{ "name": "T", "tabs": [ { "layout": { "type": "split", "axis": "row", "a": { "type": "terminal", "command": "claude" }, "b": { "type": "diff" } } } ] }"#,
        )
        .unwrap();
        let mut m = Model::new();
        let (_, panes) = instantiate(&mut m, &t, r"C:\p", "p".into(), "pwsh").unwrap();
        assert_eq!(m.panes[&panes[0]].kind, PaneKind::Terminal { profile: "pwsh".into(), cwd: Some(r"C:\p".into()), command: Some("claude".into()) });
        assert_eq!(m.panes[&panes[1]].kind, PaneKind::Diff { root: r"C:\p".into() });
        let Node::Split { ratio, .. } = &m.workspaces[0].surfaces[0].root else { panic!() };
        assert_eq!(*ratio, 0.5);
    }
}
