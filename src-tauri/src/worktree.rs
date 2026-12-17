//! "New agent workspace": a git worktree on a new branch, a workspace opened in it, and an agent
//! (claude / codex) started there, so agents working in parallel never touch each other's files.
//! Worktrees go next to the repository: `<parent>/<repo>.worktrees/<branch>`.
//! Removing it closes the workspace, deletes the worktree and optionally the branch.

use crate::app::{self, emit_state, AppState};
use hivetty_core::layout::PaneId;
use hivetty_core::model::{WorkspaceId, WorktreeInfo};
use serde::Serialize;
use std::os::windows::process::CommandExt;
use std::path::{Path, PathBuf};
use std::process::Command;
use tauri::{AppHandle, Manager};

const CREATE_NO_WINDOW: u32 = 0x0800_0000;

pub fn git(dir: &Path, args: &[&str]) -> anyhow::Result<String> {
    let out = Command::new("git").args(args).current_dir(dir).creation_flags(CREATE_NO_WINDOW).output().map_err(|e| anyhow::anyhow!("couldn't run git: {e}"))?;
    if !out.status.success() {
        let err = String::from_utf8_lossy(&out.stderr).trim().to_string();
        anyhow::bail!("git {}: {}", args.first().copied().unwrap_or(""), if err.is_empty() { "failed".into() } else { err });
    }
    Ok(String::from_utf8_lossy(&out.stdout).trim_end().to_string())
}

fn win_path(p: &str) -> PathBuf {
    PathBuf::from(p.replace('/', "\\"))
}

/// The main checkout of the repository `dir` is in (also when `dir` is inside a worktree).
pub fn main_root(dir: &Path) -> anyhow::Result<PathBuf> {
    let common = git(dir, &["rev-parse", "--path-format=absolute", "--git-common-dir"])?;
    let common = win_path(&common);
    // <main>/.git -> <main>; a bare repo has no checkout, use the top level of `dir` instead
    if common.file_name().is_some_and(|n| n == ".git") {
        if let Some(p) = common.parent() {
            return Ok(p.to_path_buf());
        }
    }
    Ok(win_path(&git(dir, &["rev-parse", "--show-toplevel"])?))
}

fn branch_exists(root: &Path, b: &str) -> bool {
    git(root, &["show-ref", "--verify", "--quiet", &format!("refs/heads/{b}")]).is_ok()
}

fn slug(s: &str) -> String {
    let mut out = String::new();
    for c in s.chars() {
        if c.is_ascii_alphanumeric() || c == '-' || c == '_' || c == '.' {
            out.push(c);
        } else if !out.ends_with('-') {
            out.push('-');
        }
    }
    out.trim_matches(['-', '.']).to_string()
}

#[derive(Serialize)]
pub struct Suggestion {
    pub repo: String,
    pub name: String,
    pub branch: String,
    /// Branch (or commit) checked out now, the default base.
    pub base: String,
    pub branches: Vec<String>,
}

/// Defaults for the "New agent workspace" dialog, for the repository `dir` is in.
pub fn suggest(dir: &str, agent: &str) -> anyhow::Result<Suggestion> {
    let root = main_root(Path::new(dir))?;
    let here = git(Path::new(dir), &["rev-parse", "--abbrev-ref", "HEAD"]).unwrap_or_else(|_| "HEAD".into());
    let prefix = format!("agent/{}", if agent.is_empty() { "work" } else { agent });
    let branch = (1..1000).map(|n| format!("{prefix}-{n}")).find(|b| !branch_exists(&root, b)).unwrap_or(prefix);
    let branches = git(&root, &["for-each-ref", "--format=%(refname:short)", "--sort=-committerdate", "refs/heads"]).unwrap_or_default().lines().take(50).map(str::to_string).collect();
    Ok(Suggestion { name: root.file_name().map(|n| n.to_string_lossy().to_string()).unwrap_or_default(), repo: root.display().to_string(), branch, base: here, branches })
}

/// Create the worktree and open a workspace in it, starting `agent` there ("" = just a shell).
/// `source`: the workspace it was started from (its account choice carries over).
pub fn create(app: &AppHandle, dir: &str, branch: &str, base: Option<&str>, agent: &str, source: Option<WorkspaceId>) -> anyhow::Result<(WorkspaceId, PaneId)> {
    let branch = branch.trim();
    if branch.is_empty() || branch.starts_with('-') || git(Path::new(dir), &["check-ref-format", "--branch", branch]).is_err() {
        anyhow::bail!("\"{branch}\" isn't a valid branch name");
    }
    let root = main_root(Path::new(dir))?;
    if branch_exists(&root, branch) {
        anyhow::bail!("branch {branch} already exists");
    }
    let name = root.file_name().map(|n| n.to_string_lossy().to_string()).unwrap_or_else(|| "repo".into());
    let parent = root.parent().map(Path::to_path_buf).unwrap_or_else(|| root.clone());
    let path = parent.join(format!("{name}.worktrees")).join(slug(branch));
    if path.exists() {
        anyhow::bail!("{} already exists", path.display());
    }
    let base = base.map(str::trim).filter(|b| !b.is_empty()).unwrap_or("HEAD");
    let base_commit = git(&root, &["rev-parse", "--verify", &format!("{base}^{{commit}}")]).map_err(|_| anyhow::anyhow!("no branch or commit named {base}"))?;
    let path_s = path.display().to_string();
    git(&root, &["worktree", "add", "-b", branch, &path_s, &base_commit])?;

    let command = match agent {
        "claude" | "codex" => Some(agent.to_string()),
        _ => None,
    };
    let st = app.state::<AppState>();
    let accounts = source.and_then(|s| {
        let m = st.model.lock();
        m.ws_index(s).map(|i| m.workspaces[i].accounts.clone())
    });
    // set up the workspace before its shell starts, so the account choice applies to it
    let kind = st.terminal_kind(None, Some(path_s.clone()), command);
    let (ws, pane) = {
        let mut m = st.model.lock();
        let (ws, pane) = m.new_workspace(Some(format!("{name}: {branch}")), kind);
        let i = m.ws_index(ws).expect("just created");
        let w = &mut m.workspaces[i];
        w.folder = Some(path_s.clone());
        if let Some(a) = accounts {
            w.accounts = a;
        }
        w.worktree = Some(WorktreeInfo { repo: root.display().to_string(), path: path_s, branch: branch.to_string(), base: Some(base_commit), agent: Some(agent.to_string()).filter(|a| !a.is_empty()) });
        (ws, pane)
    };
    if let Err(e) = app::start_pane(app, pane) {
        let closed = st.model.lock().close_workspace(ws);
        app::teardown(app, &closed);
        emit_state(app);
        return Err(e);
    }
    emit_state(app);
    Ok((ws, pane))
}

#[derive(Serialize)]
pub struct State {
    pub path: String,
    pub branch: String,
    pub exists: bool,
    /// Files with uncommitted changes (tracked or untracked).
    pub changed: usize,
    /// Commits on the branch since it was created.
    pub commits: usize,
    /// Whether the branch is merged into the branch the main checkout is on.
    pub merged: bool,
    pub main_branch: String,
}

fn info_of(app: &AppHandle, ws: WorkspaceId) -> anyhow::Result<WorktreeInfo> {
    let st = app.state::<AppState>();
    let m = st.model.lock();
    let i = m.ws_index(ws).ok_or_else(|| anyhow::anyhow!("workspace not found"))?;
    m.workspaces[i].worktree.clone().ok_or_else(|| anyhow::anyhow!("this workspace isn't a worktree"))
}

/// What removing the worktree would throw away, for the confirmation.
pub fn state(app: &AppHandle, ws: WorkspaceId) -> anyhow::Result<State> {
    let w = info_of(app, ws)?;
    let path = PathBuf::from(&w.path);
    let repo = PathBuf::from(&w.repo);
    let exists = path.is_dir();
    let changed = if exists { git(&path, &["status", "--porcelain"]).map(|s| s.lines().count()).unwrap_or(0) } else { 0 };
    let commits = w.base.as_deref().and_then(|b| git(&repo, &["rev-list", "--count", &format!("{b}..{}", w.branch)]).ok()).and_then(|n| n.trim().parse().ok()).unwrap_or(0);
    let main_branch = git(&repo, &["rev-parse", "--abbrev-ref", "HEAD"]).unwrap_or_default();
    let merged = !main_branch.is_empty() && git(&repo, &["merge-base", "--is-ancestor", &w.branch, &main_branch]).is_ok();
    Ok(State { path: w.path, branch: w.branch, exists, changed, commits, merged, main_branch })
}

/// Close the workspace and delete its worktree (and the branch if `delete_branch`).
/// Uncommitted changes are only thrown away with `force`.
pub fn remove(app: &AppHandle, ws: WorkspaceId, delete_branch: bool, force: bool) -> anyhow::Result<()> {
    let w = info_of(app, ws)?;
    let path = PathBuf::from(&w.path);
    let repo = PathBuf::from(&w.repo);
    if path.is_dir() && !force && git(&path, &["status", "--porcelain"]).is_ok_and(|s| !s.trim().is_empty()) {
        anyhow::bail!("the worktree has uncommitted changes");
    }
    // the shells (and the agent) hold the folder open: end them first
    let st = app.state::<AppState>();
    let closed = st.model.lock().close_workspace(ws);
    app::teardown(app, &closed);
    emit_state(app);
    let mut args = vec!["worktree", "remove"];
    if force {
        args.push("--force");
    }
    args.push(&w.path);
    let mut last = None;
    if path.is_dir() {
        // processes take a moment to exit and release the directory
        for _ in 0..20 {
            match git(&repo, &args) {
                Ok(_) => {
                    last = None;
                    break;
                }
                Err(e) => last = Some(e),
            }
            std::thread::sleep(std::time::Duration::from_millis(300));
        }
    }
    let _ = git(&repo, &["worktree", "prune"]);
    if let Some(e) = last {
        return Err(e.context(format!("the workspace is closed, but {} couldn't be removed", w.path)));
    }
    if delete_branch {
        git(&repo, &["branch", "-D", &w.branch])?;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn slugs() {
        assert_eq!(slug("agent/claude-1"), "agent-claude-1");
        assert_eq!(slug("feat: big thing"), "feat-big-thing");
    }

    #[test]
    fn worktree_roundtrip_in_a_scratch_repo() {
        let base = std::env::temp_dir().join(format!("hivetty-wt-{}", std::process::id()));
        let repo = base.join("proj");
        std::fs::create_dir_all(&repo).unwrap();
        let g = |args: &[&str]| git(&repo, args).unwrap();
        g(&["init", "-q", "-b", "main"]);
        g(&["-c", "user.email=t@t", "-c", "user.name=t", "commit", "-q", "--allow-empty", "-m", "init"]);
        let s = suggest(&repo.display().to_string(), "claude").unwrap();
        assert_eq!(s.branch, "agent/claude-1");
        assert_eq!(s.base, "main");
        let wt = base.join("proj.worktrees").join("agent-claude-1");
        g(&["worktree", "add", "-b", "agent/claude-1", &wt.display().to_string(), "HEAD"]);
        // from inside the worktree, the main checkout is still found
        assert_eq!(main_root(&wt).unwrap().canonicalize().unwrap(), repo.canonicalize().unwrap());
        assert_eq!(suggest(&wt.display().to_string(), "claude").unwrap().branch, "agent/claude-2");
        std::fs::remove_dir_all(&base).ok();
    }
}
