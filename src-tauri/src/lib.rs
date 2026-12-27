mod access;
mod accounts;
mod agents;
mod agent_images;
mod app;
mod browser;
mod bundled;
mod castredact;
mod chromium;
mod clipboard;
mod commands;
mod config;
mod diag;
mod files;
mod find;
mod host;
mod jobs;
mod keys;
mod metadata;
mod notify_os;
mod agent_hooks;
mod perf;
mod profiles;
mod project;
mod pty;
mod remote;
mod review;
mod routing;
mod rpc;
mod session;
mod shell_integration;
mod tmux;
mod updater;
mod usage;
mod worktree;
mod hotkey;
mod recording;
mod onboarding;
mod ostheme;

use app::AppState;
use tauri::Manager;

pub fn run() {
    diag::init();
    perf::mark("process start → run()");
    let state = AppState::new();
    bundled::init_conpty(state.config.lock().config.terminal.bundled_conpty);
    perf::mark("profiles detected, config loaded");
    tauri::Builder::default()
        .plugin(tauri_plugin_notification::init())
        .plugin(tauri_plugin_opener::init())
        .plugin(tauri_plugin_dialog::init())
        .plugin(tauri_plugin_updater::Builder::new().build())
        .plugin(hotkey::plugin())
        // Window size/position/maximized across launches; positions on monitors that are no
        // longer connected are ignored. The window starts hidden and is shown by the UI.
        .plugin(
            tauri_plugin_window_state::Builder::new()
                .with_state_flags(tauri_plugin_window_state::StateFlags::all() - tauri_plugin_window_state::StateFlags::VISIBLE - tauri_plugin_window_state::StateFlags::FULLSCREEN)
                .build(),
        )
        .manage(updater::UpdaterState::default())
        .manage(state)
        .setup(|app| {
            perf::mark("setup");
            let handle = app.handle().clone();
            // Created hidden so the saved size/position applies before it appears; show it now,
            // on the app background color, while the UI loads.
            app::show_main_window(&handle);
            rpc::start(handle.clone());
            metadata::start(handle.clone());
            config::watch(handle.clone());
            if let Some(w) = hotkey::apply(&handle) {
                hivetty_core::logln!("hivetty: {w}");
                handle.state::<AppState>().config.lock().warnings.push(w);
            }
            updater::start(handle.clone());
            agent_hooks::ensure(&handle);
            ostheme::watch(handle.clone());
            accounts::ensure_hooks(&handle);
            agents::init_toasts(&handle);
            usage::warm(handle.clone());
            routing::start(handle.clone());
            // Restoring spawns shells (and maybe browser webviews), which takes a while. Do it off
            // the main thread: the UI's page is served from the main thread, so blocking it here
            // delays the first frame. get_state waits for this to finish.
            let h = handle.clone();
            std::thread::Builder::new()
                .name("restore".into())
                .spawn(move || {
                    // install the tmux shim before any terminal starts
                    tmux::shim_dir();
                    app::restore_session(&h);
                    perf::mark("session restored");
                    if h.state::<AppState>().model.lock().workspaces.is_empty() {
                        if let Err(err) = app::act_new_workspace(&h, None, None, None, None) {
                            hivetty_core::logln!("failed to start initial workspace: {err:#}");
                        }
                    }
                    // only after restore, so an early autosave can't overwrite the saved session
                    session::autosave(h.clone());
                    app::mark_restored();
                    perf::mark("first terminal started");
                })
                .expect("spawn restore thread");
            perf::mark("setup done");
            Ok(())
        })
        .on_window_event(|window, event| {
            if let tauri::WindowEvent::ScaleFactorChanged { .. } = event {
                let app = window.app_handle().clone();
                // after the window has settled at its new scale
                std::thread::spawn(move || {
                    std::thread::sleep(std::time::Duration::from_millis(50));
                    app.state::<AppState>().browsers.reapply_bounds(&app);
                });
            }
            // Closing: give the UI a moment to hand over the latest scrollback, then close for real.
            if let tauri::WindowEvent::CloseRequested { api, .. } = event {
                if window.label() == "main" && session::begin_close(window.app_handle()) {
                    api.prevent_close();
                }
            }
            if let tauri::WindowEvent::Destroyed = event {
                if window.label() == "main" {
                    let app = window.app_handle();
                    if app.state::<AppState>().config.lock().config.session.restore {
                        if let Err(e) = session::save(app) {
                            hivetty_core::logln!("hivetty: saving session failed: {e:#}");
                        }
                    }
                    let st = app.state::<AppState>();
                    // persistent sessions: hosted shells keep running for the next launch
                    let keep = st.config.lock().config.session.persistent;
                    st.ptys.shutdown(!keep);
                    st.browsers.close_all(app);
                    st.tunnels.stop_all();
                }
            }
        })
        .invoke_handler(tauri::generate_handler![
            commands::get_state,
            commands::get_info,
            commands::new_workspace,
            commands::new_surface,
            commands::split,
            commands::close_pane,
            commands::close_surface,
            commands::close_workspace,
            commands::focus_pane,
            commands::focus_dir,
            commands::resize_pane,
            commands::set_ratio,
            commands::equalize,
            commands::toggle_zoom,
            commands::activate_workspace,
            commands::activate_workspace_index,
            commands::activate_surface,
            commands::cycle_workspace,
            commands::cycle_surface,
            commands::move_workspace,
            commands::update_workspace,
            commands::rename_surface,
            commands::mark_all_read,
            commands::clear_notifications,
            commands::jump_latest_unread,
            commands::set_app_focused,
            commands::play_attention_sound,
            commands::pty_attach,
            commands::pty_write,
            commands::pty_resize,
            commands::restart_pane,
            commands::browser_set_bounds,
            commands::browser_navigate,
            commands::browser_history,
            commands::browser_devtools,
            commands::browser_open,
            commands::browser_focus,
            commands::set_app_shortcuts,
            commands::get_config,
            commands::config_set,
            commands::config_open,
            commands::config_import_wt,
            commands::session_put_scrollback,
            commands::session_take_restored,
            commands::session_save,
            commands::session_flushed,
            commands::pane_resume_agent,
            commands::pane_dismiss_resume,
            commands::find_start,
            commands::find_cancel,
            commands::open_file_at,
            commands::project_commands,
            commands::record_start,
            commands::record_stop,
            commands::record_list,
            commands::record_read,
            commands::record_dir,
            commands::record_pick,
            commands::run_command,
            commands::browser_profiles,
            commands::browser_import,
            commands::browser_suggest,
            commands::new_ssh_workspace,
            commands::pane_drop_files,
            commands::pane_paste_clipboard,
            commands::move_surface,
            commands::set_window_fullscreen,
            commands::browser_exit_fullscreen,
            commands::host_status,
            commands::host_stop,
            commands::update_status,
            commands::ui_ready,
            commands::debug_log,
            commands::update_check,
            commands::update_install,
            commands::fs_list,
            commands::fs_stat,
            commands::media_open,
            commands::media_show,
            commands::agent_images,
            commands::agent_image,
            commands::pick_folder,
            commands::open_folder_workspace,
            commands::workspace_set_folder,
            commands::terminal_here,
            commands::reveal_path,
            commands::open_path,
            commands::accounts_status,
            commands::account_add,
            commands::account_remove,
            commands::account_set_default,
            commands::account_sign_in,
            commands::workspace_set_account,
            commands::agent_answer,
            commands::agent_request,
            commands::access_prompts,
            commands::access_answer,
            commands::diagnostics,
            commands::diagnostics_copy,
            commands::logs_open,
            commands::ui_error,
            commands::pty_paste,
            commands::pty_broadcast,
            commands::usage_summary,
            commands::usage_history,
            commands::routing_status,
            commands::routing_clear,
            commands::worktree_suggest,
            commands::worktree_create,
            commands::worktree_state,
            commands::worktree_remove,
            commands::git_diff,
            commands::git_act,
            commands::loc_count,
            commands::diff_open,
            commands::os_theme,
            commands::onboarding_status,
            commands::onboarding_hooks_setup,
            commands::onboarding_path_setup,
            commands::onboarding_done,
            commands::template_capture,
            commands::template_apply,
        ])
        .run(tauri::generate_context!())
        .expect("error while running Hivetty");
}
