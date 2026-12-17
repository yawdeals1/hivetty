//! The file explorer panel, media panes (images, video, audio shown in the app) and
//! "Open folder…".

use crate::app::{self, emit_state, AppState};
use hivetty_core::layout::{Dir, PaneId};
use hivetty_core::model::{PaneKind, WorkspaceId};
use serde::Serialize;
use std::os::windows::fs::MetadataExt;
use std::path::{Path, PathBuf};
use std::time::UNIX_EPOCH;
use tauri::{AppHandle, Manager};

pub const IMAGE_EXT: &[&str] = &["png", "jpg", "jpeg", "gif", "webp", "bmp", "svg", "ico", "avif", "apng", "jfif"];
pub const VIDEO_EXT: &[&str] = &["mp4", "webm", "mov", "m4v", "ogv", "mkv"];
pub const AUDIO_EXT: &[&str] = &["mp3", "wav", "ogg", "oga", "m4a", "aac", "flac", "opus", "weba"];

/// "image" | "video" | "audio" for files the media pane can show.
pub fn media_kind(path: &str) -> Option<&'static str> {
    let ext = Path::new(path).extension()?.to_str()?.to_ascii_lowercase();
    let ext = ext.as_str();
    if IMAGE_EXT.contains(&ext) {
        Some("image")
    } else if VIDEO_EXT.contains(&ext) {
        Some("video")
    } else if AUDIO_EXT.contains(&ext) {
        Some("audio")
    } else {
        None
    }
}

#[derive(Serialize)]
pub struct Entry {
    pub name: String,
    pub path: String,
    pub dir: bool,
    pub size: u64,
    /// Unix millis
    pub mtime: u64,
    /// Dot-files and files with the Windows hidden/system attribute.
    pub hidden: bool,
}

const FILE_ATTRIBUTE_HIDDEN: u32 = 0x2;
const FILE_ATTRIBUTE_SYSTEM: u32 = 0x4;

fn mtime_ms(md: &std::fs::Metadata) -> u64 {
    md.modified().ok().and_then(|t| t.duration_since(UNIX_EPOCH).ok()).map(|d| d.as_millis() as u64).unwrap_or(0)
}

/// Natural-ish order: folders first, then case-insensitive names with digit runs compared as numbers.
fn natural_cmp(a: &str, b: &str) -> std::cmp::Ordering {
    let (mut x, mut y) = (a.chars().peekable(), b.chars().peekable());
    loop {
        match (x.peek().copied(), y.peek().copied()) {
            (None, None) => return a.cmp(b),
            (None, _) => return std::cmp::Ordering::Less,
            (_, None) => return std::cmp::Ordering::Greater,
            (Some(c), Some(d)) if c.is_ascii_digit() && d.is_ascii_digit() => {
                let mut n1 = String::new();
                while let Some(c) = x.peek().copied().filter(char::is_ascii_digit) {
                    n1.push(c);
                    x.next();
                }
                let mut n2 = String::new();
                while let Some(d) = y.peek().copied().filter(char::is_ascii_digit) {
                    n2.push(d);
                    y.next();
                }
                let (t1, t2) = (n1.trim_start_matches('0'), n2.trim_start_matches('0'));
                let o = t1.len().cmp(&t2.len()).then_with(|| t1.cmp(t2));
                if o != std::cmp::Ordering::Equal {
                    return o;
                }
            }
            (Some(c), Some(d)) => {
                let o = c.to_lowercase().cmp(d.to_lowercase());
                if o != std::cmp::Ordering::Equal {
                    return o;
                }
                x.next();
                y.next();
            }
        }
    }
}

/// Directory listing for the explorer: folders first, natural name order.
pub fn list(path: &str) -> Result<Vec<Entry>, String> {
    let rd = std::fs::read_dir(path).map_err(|e| format!("{path}: {e}"))?;
    let mut out: Vec<Entry> = rd
        .filter_map(Result::ok)
        .filter_map(|de| {
            let name = de.file_name().to_string_lossy().into_owned();
            let p = de.path();
            // follow symlinks/junctions for the folder test, fall back to the link itself
            let md = std::fs::metadata(&p).or_else(|_| de.metadata()).ok()?;
            let attrs = md.file_attributes();
            Some(Entry {
                hidden: name.starts_with('.') || attrs & (FILE_ATTRIBUTE_HIDDEN | FILE_ATTRIBUTE_SYSTEM) != 0,
                dir: md.is_dir(),
                size: if md.is_dir() { 0 } else { md.len() },
                mtime: mtime_ms(&md),
                path: p.display().to_string(),
                name,
            })
        })
        .collect();
    out.sort_by(|a, b| b.dir.cmp(&a.dir).then_with(|| natural_cmp(&a.name, &b.name)));
    Ok(out)
}

#[derive(Serialize)]
pub struct Stat {
    pub exists: bool,
    pub dir: bool,
    pub size: u64,
    pub mtime: u64,
}

pub fn stat(path: &str) -> Stat {
    match std::fs::metadata(path) {
        Ok(md) => Stat { exists: true, dir: md.is_dir(), size: md.len(), mtime: mtime_ms(&md) },
        Err(_) => Stat { exists: false, dir: false, size: 0, mtime: 0 },
    }
}

/// Media panes can also show an image from an agent's transcript, which is never a file:
/// `agent-image://claude/<session>/<index>`.
pub const AGENT_IMAGE: &str = "agent-image://";

pub fn is_agent_image(path: &str) -> bool {
    path.starts_with(AGENT_IMAGE)
}

/// Let the UI load files from `path`'s folder through the asset protocol (media panes only
/// ever reach files this was called for).
pub fn allow_media(app: &AppHandle, path: &str) {
    if is_agent_image(path) {
        return;
    }
    let scope = app.asset_protocol_scope();
    match Path::new(path).parent().filter(|d| !d.as_os_str().is_empty()) {
        Some(dir) => {
            let _ = scope.allow_directory(dir, false);
        }
        None => {
            let _ = scope.allow_file(path);
        }
    }
}

fn absolute(path: &str, base: Option<&str>) -> PathBuf {
    let p = PathBuf::from(path.trim().trim_matches('"'));
    if p.is_absolute() {
        return p;
    }
    match base {
        Some(b) => Path::new(b).join(p),
        None => p,
    }
}

/// Show a media file: in the media pane of the current tab, or a new one split beside `near`.
pub fn open_media(app: &AppHandle, path: &str, near: Option<PaneId>) -> anyhow::Result<PaneId> {
    let st = app.state::<AppState>();
    let path = if is_agent_image(path) {
        path.to_string()
    } else {
        let base = app::cwd_of(app, near.or_else(|| st.model.lock().focused_pane()));
        let full = absolute(path, base.as_deref());
        let path = full.display().to_string();
        if !full.is_file() {
            anyhow::bail!("{path} doesn't exist");
        }
        if media_kind(&path).is_none() {
            anyhow::bail!("{path} isn't an image, video or audio file");
        }
        path
    };
    allow_media(app, &path);
    let existing = {
        let m = st.model.lock();
        let cur = near.or(m.focused_pane()).and_then(|p| m.surface_of(p)).map(|s| s.root.panes()).unwrap_or_default();
        cur.into_iter().find(|p| matches!(m.panes.get(p).map(|p| &p.kind), Some(PaneKind::Media { .. })))
    };
    if let Some(p) = existing {
        {
            let mut m = st.model.lock();
            if let Some(pane) = m.panes.get_mut(&p) {
                pane.show_media(path);
            }
            m.focus_pane(p);
        }
        emit_state(app);
        return Ok(p);
    }
    app::act_split(app, near, Dir::Right, Some(PaneKind::Media { path }))
}

/// Point an existing media pane at another file (prev/next in its folder).
pub fn show_in_pane(app: &AppHandle, pane: PaneId, path: &str) -> anyhow::Result<()> {
    if !is_agent_image(path) && (media_kind(path).is_none() || !Path::new(path).is_file()) {
        anyhow::bail!("{path} can't be shown");
    }
    allow_media(app, path);
    let st = app.state::<AppState>();
    {
        let mut m = st.model.lock();
        let p = m.panes.get_mut(&pane).ok_or_else(|| anyhow::anyhow!("no pane"))?;
        if !matches!(p.kind, PaneKind::Media { .. }) {
            anyhow::bail!("not a media pane");
        }
        p.show_media(path.to_string());
    }
    emit_state(app);
    Ok(())
}

/// Native folder picker. Blocks the calling (command) thread, not the UI.
pub fn pick_folder(app: &AppHandle, title: &str, start: Option<String>) -> Option<String> {
    use tauri_plugin_dialog::DialogExt;
    let mut d = app.dialog().file().set_title(title);
    if let Some(w) = app.get_window("main") {
        d = d.set_parent(&w);
    }
    if let Some(s) = start.filter(|s| Path::new(s).is_dir()) {
        d = d.set_directory(s);
    }
    let p = d.blocking_pick_folder()?.into_path().ok()?;
    Some(p.display().to_string())
}

/// A new workspace on `folder`: named after it, terminals start there, explorer shows it.
pub fn open_folder_workspace(app: &AppHandle, folder: &str) -> anyhow::Result<(WorkspaceId, PaneId)> {
    if !Path::new(folder).is_dir() {
        anyhow::bail!("{folder} isn't a folder");
    }
    let name = Path::new(folder).file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_else(|| folder.to_string());
    let st = app.state::<AppState>();
    let kind = st.terminal_kind(None, Some(folder.to_string()), None);
    let (ws, pane) = {
        let mut m = st.model.lock();
        let (ws, pane) = m.new_workspace(Some(name), kind);
        let i = m.ws_index(ws).expect("just created");
        m.workspaces[i].folder = Some(folder.to_string());
        (ws, pane)
    };
    app::start_pane(app, pane)?;
    emit_state(app);
    Ok((ws, pane))
}

pub fn set_workspace_folder(app: &AppHandle, ws: WorkspaceId, folder: Option<String>) -> anyhow::Result<()> {
    if let Some(f) = &folder {
        if !Path::new(f).is_dir() {
            anyhow::bail!("{f} isn't a folder");
        }
    }
    let st = app.state::<AppState>();
    {
        let mut m = st.model.lock();
        let i = m.ws_index(ws).ok_or_else(|| anyhow::anyhow!("no workspace"))?;
        m.workspaces[i].folder = folder;
    }
    emit_state(app);
    Ok(())
}

/// A terminal tab in `dir`, in the active workspace (local default shell).
pub fn terminal_here(app: &AppHandle, dir: &str) -> anyhow::Result<PaneId> {
    let st = app.state::<AppState>();
    let ws = st.model.lock().active_workspace;
    let kind = st.terminal_kind(None, Some(dir.to_string()), None);
    let pane = match ws {
        Some(ws) => st.model.lock().new_surface(ws, kind).map(|(_, p)| p).ok_or_else(|| anyhow::anyhow!("workspace not found"))?,
        None => st.model.lock().new_workspace(None, kind).1,
    };
    app::start_pane(app, pane)?;
    emit_state(app);
    Ok(pane)
}

/// Select `path` in a File Explorer window.
pub fn reveal(path: &str) -> anyhow::Result<()> {
    use std::os::windows::process::CommandExt;
    std::process::Command::new("explorer.exe").raw_arg(format!("/select,\"{path}\"")).spawn()?;
    Ok(())
}

pub fn open_default(app: &AppHandle, path: &str) -> anyhow::Result<()> {
    use tauri_plugin_opener::OpenerExt;
    app.opener().open_path(path, None::<&str>).map_err(|e| anyhow::anyhow!("{e}"))
}

/// What `hivetty open <path>` does: media in a media pane, folders as a workspace, other files
/// in the editor.
pub fn open_any(app: &AppHandle, path: &str, near: Option<PaneId>) -> anyhow::Result<serde_json::Value> {
    let st = app.state::<AppState>();
    let base = app::cwd_of(app, near.or_else(|| st.model.lock().focused_pane()));
    let full = absolute(path, base.as_deref()).display().to_string();
    let p = Path::new(&full);
    if p.is_dir() {
        let (ws, pane) = open_folder_workspace(app, &full)?;
        use tauri::Emitter;
        let _ = app.emit("show-files", ());
        return Ok(serde_json::json!({ "opened": "folder", "workspace": ws, "pane": pane, "path": full }));
    }
    if !p.is_file() {
        anyhow::bail!("{full} doesn't exist");
    }
    if p.extension().is_some_and(|e| e.eq_ignore_ascii_case("cast")) {
        // a terminal recording: the replay viewer
        use tauri::Emitter;
        let _ = app.emit("replay", &full);
        crate::app::show_window_now(app);
        return Ok(serde_json::json!({ "opened": "replay", "path": full }));
    }
    if media_kind(&full).is_some() {
        let pane = open_media(app, &full, near)?;
        return Ok(serde_json::json!({ "opened": "media", "pane": pane, "path": full }));
    }
    crate::project::open_file_at(app, &full, 1, 1, near)?;
    Ok(serde_json::json!({ "opened": "editor", "path": full }))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn kinds() {
        assert_eq!(media_kind(r"C:\a\shot.PNG"), Some("image"));
        assert_eq!(media_kind("clip.webm"), Some("video"));
        assert_eq!(media_kind("a.flac"), Some("audio"));
        assert_eq!(media_kind("main.rs"), None);
        assert_eq!(media_kind("noext"), None);
    }

    #[test]
    fn natural_order() {
        let mut v = vec!["img10.png", "img2.png", "Img1.png", "b", "a"];
        v.sort_by(|a, b| natural_cmp(a, b));
        assert_eq!(v, vec!["a", "b", "Img1.png", "img2.png", "img10.png"]);
    }

    #[test]
    fn listing() {
        let d = std::env::temp_dir().join(format!("hivetty-files-{}", std::process::id()));
        std::fs::create_dir_all(d.join("sub")).unwrap();
        std::fs::write(d.join("z.txt"), "x").unwrap();
        std::fs::write(d.join(".env"), "x").unwrap();
        let l = list(&d.display().to_string()).unwrap();
        let names: Vec<_> = l.iter().map(|e| (e.name.as_str(), e.dir, e.hidden)).collect();
        assert_eq!(names, vec![("sub", true, false), (".env", false, true), ("z.txt", false, false)]);
        std::fs::remove_dir_all(&d).ok();
    }
}
