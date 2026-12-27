//! Tauri commands invoked by the UI. Thin wrappers over Model ops + side effects.

use crate::app::{self, emit_state, AppState};
use crate::profiles::Profile;
use hivetty_core::layout::{Dir, PaneId};
use hivetty_core::model::{SurfaceId, WorkspaceId};
use std::sync::atomic::Ordering;
use tauri::ipc::{Channel, InvokeResponseBody};
use tauri::{AppHandle, State};

type R<T> = Result<T, String>;

fn e<E: std::fmt::Display>(err: E) -> String {
    err.to_string()
}

#[tauri::command(async)]
pub fn get_state(st: State<'_, AppState>) -> serde_json::Value {
    app::wait_restored();
    serde_json::to_value(&*st.model.lock()).unwrap_or_default()
}

#[derive(serde::Serialize, Clone)]
pub struct Info {
    profiles: Vec<Profile>,
    default_profile: String,
    pipe: String,
    version: &'static str,
    /// HIVETTY_DEBUG_PERF: the UI reports terminal throughput through `debug_log`.
    debug_perf: bool,
    /// "bundled" (shipped conpty.dll + OpenConsole.exe) or "inbox" (Windows' own).
    conpty: &'static str,
}

pub fn info(st: &AppState) -> Info {
    Info { profiles: st.profiles.lock().clone(), default_profile: st.default_profile.lock().clone(), pipe: st.pipe_name.clone(), version: env!("CARGO_PKG_VERSION"), debug_perf: std::env::var_os("HIVETTY_DEBUG_PERF").is_some(),
        conpty: if hivetty_core::conpty::in_use().is_some() { "bundled" } else { "inbox" },
    }
}

#[tauri::command(async)]
pub fn get_info(st: State<'_, AppState>) -> Info {
    info(&st)
}

#[tauri::command(async)]
pub fn new_workspace(app: AppHandle, name: Option<String>, profile: Option<String>, cwd: Option<String>) -> R<(WorkspaceId, PaneId)> {
    app::act_new_workspace(&app, name, profile, cwd, None).map_err(e)
}

#[tauri::command(async)]
pub fn new_surface(app: AppHandle, st: State<'_, AppState>, workspace: Option<WorkspaceId>, profile: Option<String>) -> R<PaneId> {
    let ws = workspace.or(st.model.lock().active_workspace).ok_or("no workspace")?;
    let near = {
        let m = st.model.lock();
        m.ws_index(ws).and_then(|i| {
            let w = &m.workspaces[i];
            w.surfaces.iter().find(|s| s.id == w.active_surface).map(|s| s.focused)
        })
    };
    let kind = app::kind_near(&app, near, profile, None, None);
    let (_, pane) = st.model.lock().new_surface(ws, kind).ok_or("workspace not found")?;
    app::start_pane(&app, pane).map_err(e)?;
    emit_state(&app);
    Ok(pane)
}

#[tauri::command(async)]
pub fn split(app: AppHandle, st: State<'_, AppState>, dir: Dir, pane: Option<PaneId>, profile: Option<String>) -> R<PaneId> {
    let kind = profile.map(|p| {
        let target = pane.or(st.model.lock().focused_pane());
        app::kind_near(&app, target, Some(p), None, None)
    });
    app::act_split(&app, pane, dir, kind).map_err(e)
}

#[tauri::command(async)]
pub fn close_pane(app: AppHandle, pane: PaneId) {
    app::act_close_pane(&app, pane);
}

#[tauri::command(async)]
pub fn close_surface(app: AppHandle, st: State<'_, AppState>, workspace: WorkspaceId, surface: SurfaceId) {
    let closed = st.model.lock().close_surface(workspace, surface);
    app::teardown(&app, &closed);
    emit_state(&app);
}

#[tauri::command(async)]
pub fn close_workspace(app: AppHandle, st: State<'_, AppState>, workspace: WorkspaceId) {
    let closed = st.model.lock().close_workspace(workspace);
    app::teardown(&app, &closed);
    emit_state(&app);
}

#[tauri::command(async)]
pub fn focus_pane(app: AppHandle, st: State<'_, AppState>, pane: PaneId) {
    if st.model.lock().focus_pane(pane) {
        emit_state(&app);
    }
}

#[tauri::command(async)]
pub fn focus_dir(app: AppHandle, st: State<'_, AppState>, dir: Dir) {
    if st.model.lock().focus_dir(dir).is_some() {
        emit_state(&app);
    }
}

#[tauri::command(async)]
pub fn resize_pane(app: AppHandle, st: State<'_, AppState>, dir: Dir, delta: f32) {
    if st.model.lock().resize_focused(dir, delta) {
        emit_state(&app);
    }
}

/// Set an explicit split ratio (drag handle). `path` is a list of 0/1 child choices from the root.
#[tauri::command(async)]
pub fn set_ratio(app: AppHandle, st: State<'_, AppState>, surface: SurfaceId, path: Vec<u8>, ratio: f32) {
    use hivetty_core::layout::Node;
    let mut m = st.model.lock();
    let Some(s) = m.workspaces.iter_mut().flat_map(|w| w.surfaces.iter_mut()).find(|s| s.id == surface) else { return };
    let mut node = &mut s.root;
    for step in path {
        match node {
            Node::Split { a, b, .. } => node = if step == 0 { a } else { b },
            Node::Leaf { .. } => return,
        }
    }
    if let Node::Split { ratio: r, .. } = node {
        *r = ratio.clamp(0.05, 0.95);
    }
    drop(m);
    emit_state(&app);
}

#[tauri::command(async)]
pub fn equalize(app: AppHandle, st: State<'_, AppState>) {
    {
        let mut m = st.model.lock();
        let Some(p) = m.focused_pane() else { return };
        let Some(loc) = m.locate(p) else { return };
        m.workspaces[loc.ws].surfaces[loc.surface].root.equalize();
    }
    emit_state(&app);
}

#[tauri::command(async)]
pub fn toggle_zoom(app: AppHandle, st: State<'_, AppState>) {
    st.model.lock().toggle_zoom();
    emit_state(&app);
}

#[tauri::command(async)]
pub fn activate_workspace(app: AppHandle, st: State<'_, AppState>, workspace: WorkspaceId) {
    if st.model.lock().activate_workspace(workspace) {
        emit_state(&app);
    }
}

#[tauri::command(async)]
pub fn activate_workspace_index(app: AppHandle, st: State<'_, AppState>, index: isize) {
    let id = {
        let m = st.model.lock();
        let n = m.workspaces.len();
        if n == 0 {
            return;
        }
        let i = if index < 0 { n - 1 } else { (index as usize).min(n - 1) };
        m.workspaces[i].id
    };
    st.model.lock().activate_workspace(id);
    emit_state(&app);
}

#[tauri::command(async)]
pub fn activate_surface(app: AppHandle, st: State<'_, AppState>, workspace: WorkspaceId, surface: SurfaceId) {
    if st.model.lock().activate_surface(workspace, surface) {
        emit_state(&app);
    }
}

#[tauri::command(async)]
pub fn cycle_workspace(app: AppHandle, st: State<'_, AppState>, step: isize) {
    st.model.lock().cycle_workspace(step);
    emit_state(&app);
}

#[tauri::command(async)]
pub fn cycle_surface(app: AppHandle, st: State<'_, AppState>, step: isize) {
    st.model.lock().cycle_surface(step);
    emit_state(&app);
}

#[tauri::command(async)]
pub fn move_workspace(app: AppHandle, st: State<'_, AppState>, workspace: WorkspaceId, to: usize) {
    st.model.lock().move_workspace(workspace, to);
    emit_state(&app);
}

/// Reorder a tab within its workspace.
#[tauri::command(async)]
pub fn move_surface(app: AppHandle, st: State<'_, AppState>, workspace: WorkspaceId, surface: SurfaceId, to: usize) {
    st.model.lock().move_surface(workspace, surface, to);
    emit_state(&app);
}

#[tauri::command(async)]
pub fn update_workspace(app: AppHandle, st: State<'_, AppState>, workspace: WorkspaceId, name: Option<String>, description: Option<String>, color: Option<String>, muted: Option<bool>) {
    {
        let mut m = st.model.lock();
        let Some(i) = m.ws_index(workspace) else { return };
        let w = &mut m.workspaces[i];
        if let Some(n) = name.filter(|n| !n.trim().is_empty()) {
            w.name = n;
        }
        if let Some(d) = description {
            w.description = Some(d).filter(|d| !d.is_empty());
        }
        if let Some(c) = color {
            w.color = Some(c).filter(|c| !c.is_empty());
        }
        if let Some(mu) = muted {
            w.muted = mu;
        }
    }
    emit_state(&app);
}

#[tauri::command(async)]
pub fn rename_surface(app: AppHandle, st: State<'_, AppState>, surface: SurfaceId, title: String) {
    {
        let mut m = st.model.lock();
        if let Some(s) = m.workspaces.iter_mut().flat_map(|w| w.surfaces.iter_mut()).find(|s| s.id == surface) {
            s.title = Some(title).filter(|t| !t.trim().is_empty());
        }
    }
    emit_state(&app);
}

// ---- notifications ----

#[tauri::command(async)]
pub fn mark_all_read(app: AppHandle, st: State<'_, AppState>) {
    st.model.lock().mark_all_read();
    emit_state(&app);
}

#[tauri::command(async)]
pub fn clear_notifications(app: AppHandle, st: State<'_, AppState>) {
    st.model.lock().clear_notifications();
    emit_state(&app);
}

#[tauri::command(async)]
pub fn jump_latest_unread(app: AppHandle, st: State<'_, AppState>) -> Option<PaneId> {
    let pane = st.model.lock().latest_unread()?;
    st.model.lock().focus_pane(pane);
    emit_state(&app);
    Some(pane)
}

/// Settings preview of the attention chime.
#[tauri::command(async)]
pub fn play_attention_sound() {
    crate::notify_os::attention_sound();
}

#[tauri::command(async)]
pub fn set_app_focused(app: AppHandle, st: State<'_, AppState>, focused: bool) {
    st.focused.store(focused, Ordering::Relaxed);
    if focused {
        let mut m = st.model.lock();
        if let Some(p) = m.focused_pane() {
            m.mark_pane_read(p);
        }
        drop(m);
        emit_state(&app);
    }
}

// ---- pty ----

#[tauri::command(async)]
pub fn pty_attach(st: State<'_, AppState>, pane: PaneId, channel: Channel<InvokeResponseBody>) -> bool {
    st.ptys.attach(pane, channel)
}

#[tauri::command(async)]
pub fn pty_write(app: AppHandle, pane: PaneId, data: String) {
    crate::agents::user_input(&app, pane, &data);
}

#[tauri::command(async)]
pub fn pty_resize(st: State<'_, AppState>, pane: PaneId, cols: u16, rows: u16) {
    st.ptys.resize(pane, cols, rows);
}

#[tauri::command(async)]
pub fn restart_pane(app: AppHandle, st: State<'_, AppState>, pane: PaneId) -> R<()> {
    if st.browsers.has(pane) {
        return st.browsers.eval(&app, pane, "location.reload()").map(|_| ());
    }
    st.ptys.kill(pane);
    if let Some(p) = st.model.lock().panes.get_mut(&pane) {
        p.exited = false;
        p.last_exit = None;
    }
    app::start_pane(&app, pane).map_err(e)?;
    emit_state(&app);
    Ok(())
}

// ---- browser panes ----

#[tauri::command(async)]
#[allow(clippy::too_many_arguments)]
pub fn browser_set_bounds(app: AppHandle, st: State<'_, AppState>, pane: PaneId, x: f64, y: f64, w: f64, h: f64, visible: bool) {
    st.browsers.set_bounds(&app, pane, x, y, w, h, visible);
}

#[tauri::command(async)]
pub fn browser_navigate(app: AppHandle, st: State<'_, AppState>, pane: PaneId, url: String) -> R<String> {
    st.browsers.navigate(&app, pane, &url)
}

/// action: "back" | "forward" | "reload"
#[tauri::command(async)]
pub fn browser_history(app: AppHandle, st: State<'_, AppState>, pane: PaneId, action: String) -> R<()> {
    let expr = match action.as_str() {
        "back" => "history.back()",
        "forward" => "history.forward()",
        "reload" => "location.reload()",
        _ => return Err("unknown action".into()),
    };
    st.browsers.eval(&app, pane, expr).map(|_| ())
}

/// Window fullscreen for browser panes shown full-screen.
#[tauri::command(async)]
pub fn set_window_fullscreen(app: AppHandle, on: bool) -> R<()> {
    use tauri::Manager;
    let w = app.get_window("main").ok_or("main window missing")?;
    w.set_fullscreen(on).map_err(e)
}

/// Ask the page to leave document fullscreen (e.g. a video), if it is in it.
#[tauri::command(async)]
pub fn browser_exit_fullscreen(app: AppHandle, st: State<'_, AppState>, pane: PaneId) {
    let _ = st.browsers.eval(&app, pane, "document.fullscreenElement && document.exitFullscreen(), true");
}

#[tauri::command(async)]
pub fn browser_devtools(app: AppHandle, st: State<'_, AppState>, pane: PaneId) -> R<()> {
    st.browsers.open_devtools(&app, pane)
}

#[tauri::command(async)]
pub fn browser_open(app: AppHandle, url: String, near: Option<PaneId>) -> R<PaneId> {
    app::open_in_browser(&app, &url, near).map_err(e)
}

#[tauri::command(async)]
pub fn browser_focus(app: AppHandle, st: State<'_, AppState>, pane: PaneId) {
    st.browsers.focus(&app, pane);
}

/// The UI's active shortcut chords, so browser webviews can forward them instead of eating them.
#[tauri::command]
pub fn set_app_shortcuts(chords: Vec<String>) {
    crate::browser::set_app_chords(chords);
}

// ---- config ----

#[tauri::command(async)]
pub fn get_config(st: State<'_, AppState>) -> crate::config::ConfigState {
    crate::config::state(&st)
}

/// Set one setting. `remove: true` deletes the key; otherwise `value` (null allowed) is stored.
#[tauri::command(async)]
pub fn config_set(app: AppHandle, path: Vec<String>, value: Option<serde_json::Value>, remove: Option<bool>) -> R<crate::config::ConfigState> {
    let v = if remove.unwrap_or(false) { None } else { Some(value.unwrap_or(serde_json::Value::Null)) };
    crate::config::set(&app, &path, v)
}

#[tauri::command(async)]
pub fn config_open(app: AppHandle) -> R<()> {
    use tauri_plugin_opener::OpenerExt;
    let p = crate::config::config_path();
    // .json may have no handler; fall back to Notepad
    if app.opener().open_path(p.display().to_string(), None::<&str>).is_err() {
        std::process::Command::new("notepad.exe").arg(&p).spawn().map_err(e)?;
    }
    Ok(())
}

#[tauri::command(async)]
pub fn os_theme() -> &'static str {
    if crate::ostheme::is_light() {
        "light"
    } else {
        "dark"
    }
}

#[tauri::command(async)]
pub fn onboarding_status() -> crate::onboarding::Status {
    crate::onboarding::status()
}

#[tauri::command(async)]
pub fn onboarding_hooks_setup() -> R<String> {
    crate::onboarding::hooks_setup()
}

#[tauri::command(async)]
pub fn onboarding_path_setup() -> R<String> {
    crate::onboarding::path_setup()
}

#[tauri::command(async)]
pub fn onboarding_done() -> R<()> {
    crate::onboarding::done()
}

// ---- workspace templates ----

#[tauri::command(async)]
pub fn template_capture(st: State<'_, AppState>, workspace: WorkspaceId, name: String) -> R<hivetty_core::template::Captured> {
    hivetty_core::template::capture(&st.model.lock(), workspace, &name).ok_or_else(|| "nothing in this workspace can go in a template".to_string())
}

/// Lay a template out as a new workspace on `folder`.
#[tauri::command(async)]
pub fn template_apply(app: AppHandle, template: hivetty_core::template::WorkspaceTemplate, folder: String) -> R<WorkspaceId> {
    app::apply_template(&app, &template, &folder)
}

#[tauri::command(async)]
pub fn config_import_wt(path: Option<String>, text: Option<String>) -> R<Vec<hivetty_core::config::Theme>> {
    crate::config::wt_schemes(path, text)
}

// ---- session ----

#[tauri::command(async)]
pub fn session_put_scrollback(st: State<'_, AppState>, pane: PaneId, data: String) {
    if st.model.lock().panes.contains_key(&pane) {
        st.session.put_scrollback(pane, data);
    }
}

#[tauri::command(async)]
pub fn session_take_restored(st: State<'_, AppState>, pane: PaneId) -> Option<String> {
    st.session.take_restored(pane)
}

#[tauri::command(async)]
pub fn session_save(app: AppHandle) -> R<String> {
    crate::session::save(&app).map(|p| p.display().to_string()).map_err(e)
}

#[tauri::command(async)]
pub fn session_flushed(app: AppHandle) {
    crate::session::flushed(&app);
}

#[tauri::command(async)]
pub fn pane_resume_agent(app: AppHandle, pane: PaneId) -> R<()> {
    app::resume_agent(&app, pane).map_err(e)
}

#[tauri::command(async)]
pub fn pane_dismiss_resume(app: AppHandle, st: State<'_, AppState>, pane: PaneId) {
    if let Some(p) = st.model.lock().panes.get_mut(&pane) {
        p.resumable = false;
    }
    emit_state(&app);
}

// ---- find in files ----

#[tauri::command(async)]
pub fn find_start(st: State<'_, AppState>, opts: crate::find::FindOpts, channel: Channel<serde_json::Value>) -> R<u64> {
    st.find.start(opts, channel)
}

#[tauri::command(async)]
pub fn find_cancel(st: State<'_, AppState>) {
    st.find.cancel();
}

#[tauri::command(async)]
pub fn open_file_at(app: AppHandle, path: String, line: Option<u64>, col: Option<u64>, near: Option<PaneId>) -> R<()> {
    crate::project::open_file_at(&app, &path, line.unwrap_or(1), col.unwrap_or(1), near).map_err(e)
}

// ---- custom commands ----

#[tauri::command(async)]
pub fn project_commands(app: AppHandle, pane: Option<PaneId>) -> crate::project::Listing {
    crate::project::list(&app, pane)
}

#[tauri::command(async)]
pub fn run_command(app: AppHandle, command: crate::project::Resolved, pane: Option<PaneId>) -> R<PaneId> {
    crate::project::run(&app, &command, pane).map_err(e)
}

// ---- import from Chrome / Edge (opt-in) ----

#[tauri::command(async)]
pub fn browser_profiles() -> Vec<crate::chromium::BrowserProfile> {
    crate::chromium::list_profiles()
}

/// Import history and/or cookies from a local Chromium profile into browser pane `pane`.
#[tauri::command(async)]
pub fn browser_import(app: AppHandle, pane: PaneId, profile: String, cookies: bool, history: bool, domains: Vec<String>) -> R<serde_json::Value> {
    crate::chromium::import(&app, pane, &profile, cookies, history, &domains).map_err(e)
}

#[tauri::command(async)]
pub fn browser_suggest(app: AppHandle, query: String) -> Vec<serde_json::Value> {
    crate::chromium::suggest(&app, &query, 8)
}

// ---- remote workspaces, file drops, session host ----

/// Open a workspace on `host` over ssh (`user@host[:port]`).
#[tauri::command(async)]
pub fn new_ssh_workspace(app: AppHandle, host: String, command: Option<String>) -> R<(WorkspaceId, PaneId)> {
    let r = hivetty_core::remote::Remote::parse(&host)?;
    app::act_ssh_workspace(&app, r, None, None, command.filter(|c| !c.trim().is_empty())).map_err(e)
}

/// Files dropped on a terminal: paste their paths (ssh panes upload them first).
#[tauri::command(async)]
pub fn pane_drop_files(app: AppHandle, pane: PaneId, paths: Vec<String>) -> R<()> {
    crate::remote::drop_files(&app, pane, paths).map_err(e)
}

/// Ctrl+V with no text on the clipboard: copied files or an image (screenshot). Returns the
/// text for the UI to paste (bracketed, so agents see a paste); `None` if there was nothing.
#[tauri::command(async)]
pub fn pane_paste_clipboard(app: AppHandle, pane: PaneId) -> R<Option<String>> {
    crate::clipboard::paste_non_text(&app, pane).map_err(e)
}

/// Session host status for Settings: running, its shells, and how many belong to this window.
#[tauri::command(async)]
pub fn host_status(st: State<'_, AppState>) -> serde_json::Value {
    match st.ptys.existing_host() {
        Some(h) => {
            let sessions = h.list().unwrap_or_default();
            let live = sessions.iter().filter(|s| s["exited"] != true).count();
            serde_json::json!({ "running": true, "sessions": sessions.len(), "live": live, "exe": crate::host::host_exe().map(|p| p.display().to_string()) })
        }
        None => serde_json::json!({ "running": false, "sessions": 0, "live": 0, "exe": crate::host::host_exe().map(|p| p.display().to_string()) }),
    }
}

/// Stop the session host, ending every shell it holds (those panes show as exited).
#[tauri::command(async)]
pub fn host_stop(st: State<'_, AppState>) -> R<()> {
    if let Some(h) = st.ptys.existing_host() {
        let _ = h.call("shutdown", serde_json::json!({}));
    }
    Ok(())
}

#[tauri::command(async)]
pub fn update_status(app: AppHandle) -> crate::updater::Status {
    crate::updater::status(&app)
}

#[tauri::command]
pub async fn update_check(app: AppHandle) -> R<crate::updater::Status> {
    crate::updater::check(&app).await
}

#[tauri::command]
pub async fn update_install(app: AppHandle, progress: Channel<crate::updater::Progress>) -> R<()> {
    crate::updater::install(&app, progress).await
}

/// The UI has drawn its first frame (startup timing; also shows the window if it isn't yet).
#[tauri::command]
pub fn ui_ready(app: AppHandle, script_ms: Option<f64>, frame_ms: Option<f64>, bundle_ms: Option<f64>) {
    if let (Some(s), Some(f)) = (script_ms, frame_ms) {
        let b = bundle_ms.unwrap_or(-1.0);
        crate::perf::mark(&format!("ui first frame (after navigation: bundle loaded {b:.0} ms, app code ran {s:.0} ms, first frame {f:.0} ms)"));
    } else {
        crate::perf::mark("ui first frame");
    }
    crate::app::show_main_window(&app);
}

/// Diagnostics from the UI (only sent when HIVETTY_DEBUG_PERF is set).
#[tauri::command]
pub fn debug_log(msg: String) {
    hivetty_core::logln!("[ui] {msg}");
}

// ---- files, media, folders ----

#[tauri::command(async)]
pub fn fs_list(path: String) -> R<Vec<crate::files::Entry>> {
    crate::files::list(&path)
}

#[tauri::command(async)]
pub fn fs_stat(path: String) -> crate::files::Stat {
    crate::files::stat(&path)
}

/// Show an image/video/audio file in a media pane beside `near`.
#[tauri::command(async)]
pub fn media_open(app: AppHandle, path: String, near: Option<PaneId>) -> R<PaneId> {
    crate::files::open_media(&app, &path, near).map_err(e)
}

/// Point a media pane at another file.
#[tauri::command(async)]
pub fn media_show(app: AppHandle, pane: PaneId, path: String) -> R<()> {
    crate::files::show_in_pane(&app, pane, &path).map_err(e)
}

/// Images in a Claude Code session's transcript (pasted, or returned by tools like screenshots).
#[tauri::command(async)]
pub fn agent_images(session: String) -> R<Vec<crate::agent_images::ImageMeta>> {
    crate::agent_images::list(&session).map_err(e)
}

#[tauri::command(async)]
pub fn agent_image(session: String, index: usize) -> R<crate::agent_images::ImageData> {
    crate::agent_images::get(&session, index).map_err(e)
}

#[tauri::command(async)]
pub fn pick_folder(app: AppHandle, title: Option<String>, start: Option<String>) -> Option<String> {
    crate::files::pick_folder(&app, title.as_deref().unwrap_or("Open folder"), start)
}

#[tauri::command(async)]
pub fn open_folder_workspace(app: AppHandle, path: String) -> R<(WorkspaceId, PaneId)> {
    crate::files::open_folder_workspace(&app, &path).map_err(e)
}

#[tauri::command(async)]
pub fn workspace_set_folder(app: AppHandle, workspace: WorkspaceId, path: Option<String>) -> R<()> {
    crate::files::set_workspace_folder(&app, workspace, path).map_err(e)
}

#[tauri::command(async)]
pub fn terminal_here(app: AppHandle, path: String) -> R<PaneId> {
    crate::files::terminal_here(&app, &path).map_err(e)
}

// ---- session recording ----

#[tauri::command(async)]
pub fn record_start(app: AppHandle, pane: Option<PaneId>, path: Option<String>) -> R<String> {
    crate::recording::start(&app, pane, path).map(|(_, p)| p.display().to_string()).map_err(e)
}

#[tauri::command(async)]
pub fn record_stop(app: AppHandle, pane: Option<PaneId>) -> R<String> {
    crate::recording::stop(&app, pane).map(|p| p.display().to_string()).map_err(e)
}

#[tauri::command(async)]
pub fn record_list(app: AppHandle) -> Vec<crate::recording::Active> {
    crate::recording::list(&app)
}

#[tauri::command(async)]
pub fn record_read(path: String) -> R<String> {
    crate::recording::read(&path).map_err(e)
}

#[tauri::command(async)]
pub fn record_pick(app: AppHandle) -> Option<String> {
    crate::recording::pick(&app)
}

#[tauri::command(async)]
pub fn record_dir() -> String {
    let d = crate::recording::default_dir();
    let _ = std::fs::create_dir_all(&d);
    d.display().to_string()
}

#[tauri::command(async)]
pub fn reveal_path(path: String) -> R<()> {
    crate::files::reveal(&path).map_err(e)
}

#[tauri::command(async)]
pub fn open_path(app: AppHandle, path: String) -> R<()> {
    crate::files::open_default(&app, &path).map_err(e)
}

// ---- Claude Code / Codex accounts ----

#[tauri::command(async)]
pub fn accounts_status(app: AppHandle) -> Vec<crate::accounts::Status> {
    crate::accounts::status(&app)
}

#[tauri::command(async)]
pub fn account_add(app: AppHandle, tool: String, name: String, dir: Option<String>, copy_settings: bool) -> R<hivetty_core::config::Account> {
    crate::accounts::add(&app, &tool, &name, dir, copy_settings)
}

#[tauri::command(async)]
pub fn account_remove(app: AppHandle, tool: String, id: String, delete_files: bool) -> R<()> {
    crate::accounts::remove(&app, &tool, &id, delete_files)
}

#[tauri::command(async)]
pub fn account_set_default(app: AppHandle, tool: String, id: String) -> R<()> {
    crate::accounts::set_default(&app, &tool, &id)
}

#[tauri::command(async)]
pub fn account_sign_in(app: AppHandle, tool: String, id: String) -> R<()> {
    crate::accounts::sign_in(&app, &tool, &id)
}

/// `id`: an account id, "default" (the tool's own login) or null (use the settings default).
#[tauri::command(async)]
pub fn workspace_set_account(app: AppHandle, workspace: WorkspaceId, tool: String, id: Option<String>) -> R<()> {
    crate::accounts::set_workspace(&app, workspace, &tool, id)
}

// ---- agents: status board, approvals, broadcast, usage ----

/// Answer one permission prompt (`prompt` = its id): `choice` = allow | always | deny.
#[tauri::command(async)]
pub fn agent_answer(app: AppHandle, pane: PaneId, prompt: String, choice: String) -> R<()> {
    crate::agents::answer(&app, pane, &prompt, &choice).map_err(e)
}

/// A pending permission request with its full text.
#[tauri::command(async)]
pub fn agent_request(app: AppHandle, id: String) -> Option<hivetty_core::approval::ToolRequest> {
    crate::agents::request_detail(&app, &id)
}

/// Things programs asked to do over the pipe that need a click.
#[tauri::command(async)]
pub fn access_prompts(app: AppHandle) -> Vec<crate::access::Prompt> {
    crate::access::list(&app)
}

/// `choice` = once | remember | deny.
#[tauri::command(async)]
pub fn access_answer(app: AppHandle, id: String, choice: String) {
    crate::access::answer(&app, &id, &choice);
}

/// Version, system and log details for a bug report, with secrets masked.
#[tauri::command(async)]
pub fn diagnostics(app: AppHandle) -> String {
    crate::diag::report(&app)
}

/// Put the report on the clipboard.
#[tauri::command(async)]
pub fn diagnostics_copy(app: AppHandle) -> R<()> {
    arboard::Clipboard::new().and_then(|mut c| c.set_text(crate::diag::report(&app))).map_err(e)
}

#[tauri::command(async)]
pub fn logs_open(app: AppHandle) -> R<()> {
    crate::files::open_default(&app, &crate::diag::log_dir().display().to_string()).map_err(e)
}

/// An error in the UI (uncaught exception, rejected promise).
#[tauri::command]
pub fn ui_error(msg: String) {
    hivetty_core::logln!("[ui] {}", hivetty_core::hooks::truncate(&msg, 4000));
}

/// Paste text into a pane (bracketed when it has several lines), then press Enter if `submit`.
#[tauri::command(async)]
pub fn pty_paste(app: AppHandle, pane: PaneId, text: String, submit: bool) -> R<()> {
    crate::agents::paste(&app, pane, &text, submit).map_err(e)
}

/// Type the same text into several panes. Returns how many got it.
#[tauri::command(async)]
pub fn pty_broadcast(app: AppHandle, panes: Vec<PaneId>, text: String, submit: bool) -> usize {
    crate::agents::broadcast(&app, &panes, &text, submit)
}

#[tauri::command(async)]
pub fn usage_summary(app: AppHandle) -> crate::usage::Summary {
    crate::usage::summary(&app)
}

/// Tokens per account per day for the last `days` days.
#[tauri::command(async)]
pub fn usage_history(app: AppHandle, days: u32) -> crate::usage::History {
    crate::usage::history(&app, days)
}

/// Accounts out of their plan limit right now, and where work goes meanwhile.
#[tauri::command(async)]
pub fn routing_status(app: AppHandle) -> crate::routing::Status {
    crate::routing::status(&app)
}

/// Treat an account as available again before its limit's reset time.
#[tauri::command(async)]
pub fn routing_clear(app: AppHandle, tool: String, id: String) {
    crate::routing::clear(&app, &tool, &id)
}

// ---- agent worktrees ----

#[tauri::command(async)]
pub fn worktree_suggest(dir: String, agent: String) -> R<crate::worktree::Suggestion> {
    crate::worktree::suggest(&dir, &agent).map_err(e)
}

#[tauri::command(async)]
pub fn worktree_create(app: AppHandle, dir: String, branch: String, base: Option<String>, agent: String, source: Option<WorkspaceId>) -> R<(WorkspaceId, PaneId)> {
    crate::worktree::create(&app, &dir, &branch, base.as_deref(), &agent, source).map_err(e)
}

#[tauri::command(async)]
pub fn worktree_state(app: AppHandle, workspace: WorkspaceId) -> R<crate::worktree::State> {
    crate::worktree::state(&app, workspace).map_err(e)
}

#[tauri::command(async)]
pub fn worktree_remove(app: AppHandle, workspace: WorkspaceId, delete_branch: bool, force: bool) -> R<()> {
    crate::worktree::remove(&app, workspace, delete_branch, force).map_err(|err| format!("{err:#}"))
}

// ---- diff review ----

#[tauri::command(async)]
pub fn git_diff(root: String) -> R<crate::review::Diff> {
    crate::review::diff(&root).map_err(e)
}

#[tauri::command(async)]
pub fn git_act(root: String, sig: String, section: String, path: String, hunk: Option<usize>, action: String) -> R<()> {
    crate::review::act(&root, &sig, &section, &path, hunk, &action).map_err(e)
}

#[tauri::command(async)]
pub fn loc_count(dir: String) -> R<crate::review::Loc> {
    crate::review::loc(&dir).map_err(e)
}

/// Show the diff of the repository `dir` is in: in the current tab's diff pane, or a new one
/// split beside `near`.
#[tauri::command(async)]
pub fn diff_open(app: AppHandle, dir: Option<String>, near: Option<PaneId>) -> R<PaneId> {
    open_diff(&app, dir, near)
}

pub fn open_diff(app: &AppHandle, dir: Option<String>, near: Option<PaneId>) -> R<PaneId> {
    use hivetty_core::model::PaneKind;
    use tauri::Manager;
    let st = app.state::<AppState>();
    let near = near.or(st.model.lock().focused_pane());
    let dir = dir.or_else(|| {
        let m = st.model.lock();
        let p = near.and_then(|p| m.panes.get(&p));
        p.and_then(|p| p.git.as_ref().map(|g| g.root.clone()).or_else(|| p.local_cwd.clone())).or_else(|| near.and_then(|p| m.workspace_of(p)).and_then(|w| w.folder.clone()))
    });
    let dir = dir.ok_or("no folder to show changes for")?;
    let root = crate::worktree::git(std::path::Path::new(&dir), &["rev-parse", "--show-toplevel"]).map_err(|_| format!("{dir} isn't in a git repository"))?.replace('/', "\\");
    let existing = {
        let m = st.model.lock();
        near.and_then(|p| m.surface_of(p)).map(|s| s.root.panes()).unwrap_or_default().into_iter().find(|p| matches!(m.panes.get(p).map(|p| &p.kind), Some(PaneKind::Diff { .. })))
    };
    if let Some(p) = existing {
        {
            let mut m = st.model.lock();
            if let Some(pn) = m.panes.get_mut(&p) {
                pn.kind = PaneKind::Diff { root: root.clone() };
                pn.cwd = Some(root.clone());
                pn.local_cwd = Some(root);
            }
            m.focus_pane(p);
        }
        emit_state(app);
        return Ok(p);
    }
    app::act_split(app, near, Dir::Right, Some(PaneKind::Diff { root })).map_err(e)
}
