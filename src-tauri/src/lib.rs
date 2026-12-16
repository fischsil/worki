mod accounts;
mod activity;
mod agents;
mod awake;
mod commands;
mod delegate;
#[cfg_attr(target_os = "macos", path = "dictation.rs")]
#[cfg_attr(target_os = "linux", path = "dictation_unsupported.rs")]
#[cfg_attr(windows, path = "dictation_unsupported.rs")]
mod dictation;
mod isolation;
mod jobs;
mod logging;
mod native;
mod openers;
mod rpc;
mod sessions;
mod snippets;
mod ws;

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;

#[cfg(target_os = "macos")]
use tauri::menu::{AboutMetadata, PredefinedMenuItem};
use tauri::menu::{Menu, MenuItem};
use tauri::{AppHandle, Manager, RunEvent, WindowEvent};
use tauri_plugin_opener::OpenerExt;
use worki_core::ProjectService;
use worki_pty::{SessionHost, SessionInfo, SessionState};

pub struct AppState {
    pub projects: Arc<ProjectService>,
    pub sessions: Arc<SessionHost>,
    pub awake: Arc<awake::KeepAwake>,
    pub app: tauri::AppHandle,
}

impl AppState {
    pub(crate) fn close_sessions(&self, matches: impl Fn(&SessionInfo) -> bool) {
        for session in self.sessions.list().iter().filter(|s| matches(s)) {
            if session.kind == worki_pty::SessionKind::Chat {
                sessions::end_remote(self, &session.id);
            }
            self.sessions.close(&session.id).ok();
        }
    }
}

type CmdResult<T> = std::result::Result<T, String>;

fn err(e: impl std::fmt::Display) -> String {
    e.to_string()
}

fn err_chain(e: anyhow::Error) -> String {
    format!("{e:#}")
}

/// Runs blocking work off the async runtime, still reporting to the activity it belongs to.
fn spawn_traced<T: Send + 'static>(
    f: impl FnOnce() -> T + Send + 'static,
) -> tauri::async_runtime::JoinHandle<T> {
    tauri::async_runtime::spawn_blocking(worki_core::trace::carry(f))
}

/// Runs blocking work off the async runtime; errors keep their whole context chain.
async fn blocking<T: Send + 'static>(
    f: impl FnOnce() -> anyhow::Result<T> + Send + 'static,
) -> CmdResult<T> {
    spawn_traced(f).await.map_err(err)?.map_err(err_chain)
}

/// Opens the window at most of the screen's usable area, up to a size where more room stops
/// helping.
fn fit_to_screen(window: &tauri::WebviewWindow) {
    let Ok(Some(monitor)) = window.current_monitor() else {
        return;
    };
    let area = monitor
        .work_area()
        .size
        .to_logical::<f64>(monitor.scale_factor());
    let size = tauri::LogicalSize::new(
        (area.width * 0.9).min(1800.0),
        (area.height * 0.9).min(1120.0),
    );
    window.set_size(size).ok();
    window.center().ok();
}

const OPEN_SETTINGS: &str = "open-settings";
const SHOW_LOGS: &str = "show-logs";

/// Tauri's default menu, with worki's icon in the About panel, Settings below it and the log
/// folder under Help.
fn app_menu(app: &AppHandle) -> tauri::Result<Menu<tauri::Wry>> {
    let menu = Menu::default(app)?;
    #[cfg(target_os = "macos")]
    if let Some(app_submenu) = menu.items()?.first().and_then(|item| item.as_submenu()) {
        let info = app.package_info();
        let config = app.config();
        let about = PredefinedMenuItem::about(
            app,
            None,
            Some(AboutMetadata {
                name: Some(info.name.clone()),
                version: Some(info.version.to_string()),
                copyright: config.bundle.copyright.clone(),
                authors: config.bundle.publisher.clone().map(|p| vec![p]),
                icon: Some(tauri::include_image!("icons/128x128@2x.png")),
                ..Default::default()
            }),
        )?;
        app_submenu.remove_at(0)?;
        app_submenu.insert(&about, 0)?;
        let settings =
            MenuItem::with_id(app, OPEN_SETTINGS, "Settings…", true, Some("CmdOrCtrl+,"))?;
        app_submenu.insert(&settings, 2)?;
        app_submenu.insert(&PredefinedMenuItem::separator(app)?, 3)?;
    }
    let help = menu
        .items()?
        .iter()
        .filter_map(|item| item.as_submenu().cloned())
        .find(|submenu| submenu.text().is_ok_and(|text| text == "Help"));
    if let Some(help) = help {
        help.append(&MenuItem::with_id(
            app,
            SHOW_LOGS,
            "Show Log Folder",
            true,
            None::<&str>,
        )?)?;
    }
    Ok(menu)
}

pub fn run() {
    let context = tauri::generate_context!();
    let mut origins = vec!["tauri://localhost".into(), "http://tauri.localhost".into()];
    if cfg!(debug_assertions) {
        origins.extend(
            context
                .config()
                .build
                .dev_url
                .as_ref()
                .map(|url| url.origin().ascii_serialization()),
        );
    }
    let ws = ws::Server::bind(origins).expect("binding the websocket server");
    let events = ws::Events::new();
    let app = tauri::Builder::default()
        .manage(events.clone())
        .plugin(
            tauri::plugin::Builder::<tauri::Wry>::new("worki-ws")
                .js_init_script(ws.init_script().expect("reading the websocket port"))
                .build(),
        )
        .menu(app_menu)
        .on_menu_event(|app, event| {
            if event.id() == OPEN_SETTINGS {
                crate::rpc::emit(app, OPEN_SETTINGS, ());
            } else if event.id() == SHOW_LOGS {
                if let Ok(dir) = app.path().app_log_dir() {
                    std::fs::create_dir_all(&dir).ok();
                    app.opener()
                        .open_path(dir.to_string_lossy(), None::<&str>)
                        .ok();
                }
            }
        })
        .plugin(tauri_plugin_dialog::init())
        .plugin(tauri_plugin_opener::init())
        .plugin(tauri_plugin_notification::init())
        .plugin(tauri_plugin_updater::Builder::new().build())
        .setup(|app| {
            let log_dir = app.path().app_log_dir()?;
            match logging::init(&log_dir) {
                Ok(guard) => {
                    app.manage(guard);
                }
                Err(e) => eprintln!("logging to {}: {e:#}", log_dir.display()),
            }
            tracing::info!(
                "worki {} on {} {}",
                app.package_info().version,
                std::env::consts::OS,
                std::env::consts::ARCH
            );
            let projects = ProjectService::open_default()?;
            if let Err(e) = projects.migrate_secrets() {
                tracing::warn!("moving secrets: {e:#}");
            }
            if let Err(e) = projects.tidy_account_folders() {
                tracing::warn!("tidying account folders: {e:#}");
            }
            let awake = Arc::new(awake::KeepAwake::new(
                projects.keep_awake().unwrap_or(false),
            ));
            let handle = app.handle().clone();
            let on_change = awake.clone();
            let sessions = SessionHost::new(Arc::new(move |info: &SessionInfo| {
                on_change.session_changed(info);
                if matches!(info.state, SessionState::Exited { .. }) {
                    handle.state::<delegate::McpLinks>().end(&info.id);
                }
                crate::rpc::emit(&handle, "session-changed", info);
            }));
            app.manage(delegate::McpLinks::default());
            app.manage(activity::Activities::default());
            app.manage(accounts::Logins::default());
            app.manage(sessions::AccountChecks::default());
            app.manage(snippets::Snippets::default());
            app.manage(jobs::JobRuns::default());
            app.manage(native::PendingUpdate::default());
            app.manage(AppState {
                projects: Arc::new(projects),
                sessions: Arc::new(sessions),
                awake,
                app: app.handle().clone(),
            });

            jobs::start_scheduler(app.handle().clone());
            let handle = app.handle().clone();
            let dispatch: ws::Dispatch = std::sync::Arc::new(move |conn, cmd, args| {
                dispatch(handle.clone(), conn, cmd, args)
            });
            tauri::async_runtime::spawn(ws.serve(dispatch, events));

            if let Some(window) = app.get_webview_window("main") {
                fit_to_screen(&window);
            }

            #[cfg(target_os = "macos")]
            if let Some(window) = app.get_webview_window("main") {
                use window_vibrancy::{
                    apply_vibrancy, NSVisualEffectMaterial, NSVisualEffectState,
                };
                apply_vibrancy(
                    &window,
                    NSVisualEffectMaterial::Sidebar,
                    Some(NSVisualEffectState::FollowsWindowActiveState),
                    None,
                )
                .ok();
            }
            Ok(())
        })
        .build(context)
        .expect("error while building worki");

    app.run(|app, event| match event {
        RunEvent::WindowEvent {
            label,
            event: WindowEvent::CloseRequested { api, .. },
            ..
        } if label == "main" && !STOPPED.load(Ordering::SeqCst) => {
            api.prevent_close();
            quit(app);
        }
        RunEvent::WindowEvent {
            event: WindowEvent::DragDrop(drop),
            ..
        } => native::drag_drop(app, &drop),
        RunEvent::ExitRequested { api, .. } if !STOPPED.load(Ordering::SeqCst) => {
            api.prevent_exit();
            quit(app);
        }
        _ => {}
    });
}

static QUITTING: AtomicBool = AtomicBool::new(false);
static STOPPED: AtomicBool = AtomicBool::new(false);

/// Keeps the window open while sessions end and environments stop, so the UI can show that
/// quitting is in progress, then exits.
fn quit(app: &AppHandle) {
    if QUITTING.swap(true, Ordering::SeqCst) {
        return;
    }
    crate::rpc::emit(app, "app-quitting", ());
    let app = app.clone();
    std::thread::spawn(move || {
        stop_everything(&app.state::<AppState>());
        STOPPED.store(true, Ordering::SeqCst);
        app.exit(0);
    });
}

fn stop_everything(state: &AppState) {
    state.sessions.kill_all();
    let stop = state
        .projects
        .isolation_settings()
        .is_ok_and(|s| s.stop_on_quit);
    if stop {
        for isolation in state.projects.isolations_in_use().unwrap_or_default() {
            if let Err(e) = isolation.backend().shutdown() {
                tracing::warn!("stopping {}: {e:#}", isolation.label());
            }
        }
    }
}

worki_macros::commands![
    activity::activities,
    commands::list_projects,
    commands::add_project,
    commands::add_remote_project,
    commands::ssh_password_set,
    commands::set_ssh_password,
    commands::update_project,
    commands::remove_project,
    commands::reorder_projects,
    commands::setup_scripts,
    commands::list_worktrees,
    commands::list_branches,
    commands::worktree_status,
    commands::branch_changes,
    commands::ssh_hosts,
    commands::save_ssh_host,
    commands::delete_ssh_host,
    commands::file_diff,
    openers::opener_settings,
    openers::save_opener_settings,
    openers::opener_app_from_path,
    openers::open_in_app,
    openers::app_icon,
    commands::create_worktree,
    commands::create_pr_worktree,
    commands::open_pull_requests,
    commands::remove_worktree,
    commands::agent_settings,
    commands::save_agent_profiles,
    commands::set_remote_control,
    awake::keep_awake,
    awake::set_keep_awake,
    commands::set_claude_settings,
    commands::host_claude_settings,
    commands::default_claude_settings,
    isolation::isolation_settings,
    isolation::save_isolation_settings,
    isolation::isolation_doctor,
    isolation::isolation_fix,
    isolation::isolation_remove,
    isolation::isolation_build_image,
    isolation::worktree_isolation,
    isolation::set_worktree_isolation,
    isolation::warm_worktree,
    accounts::add_account,
    accounts::remove_account,
    accounts::set_default_account,
    accounts::log_in_account,
    accounts::enter_login_code,
    accounts::cancel_login,
    accounts::set_project_account,
    accounts::set_project_sign_in,
    accounts::project_agent_dir,
    agents::built_in_agents,
    accounts::project_environment,
    accounts::set_project_environment,
    accounts::project_shared_dir,
    accounts::account_token_set,
    accounts::set_account_token,
    accounts::obtain_account_token,
    agents::agent_statuses,
    agents::share_agent,
    agents::sign_in_agent,
    isolation::secret_status,
    isolation::set_secret,
    isolation::delete_secret,
    isolation::set_variable,
    isolation::delete_variable,
    sessions::list_sessions,
    sessions::spawn_session,
    sessions::spawn_worktree_shell,
    sessions::spawn_chat_session,
    sessions::send_chat_message,
    sessions::answer_chat_permission,
    sessions::chat_image,
    dictation::dictation_access,
    dictation::start_dictation,
    dictation::stop_dictation,
    dictation::cancel_dictation,
    sessions::interrupt_chat,
    sessions::background_chat_commands,
    sessions::stop_chat_tasks,
    snippets::run_snippet,
    snippets::stop_snippet,
    sessions::session_continue_command,
    sessions::change_chat_setting,
    sessions::attach_session,
    sessions::detach_session,
    sessions::write_session,
    sessions::resize_session,
    sessions::dismiss_attention,
    sessions::close_session,
    sessions::reconnect_session,
    sessions::restore_remote_sessions,
    sessions::restore_agent_sessions,
    commands::save_environment_template,
    commands::snapshot_cleanup,
    commands::set_snapshot_cleanup,
    commands::environment_templates,
    commands::snapshots,
    commands::save_file,
    commands::write_clipboard,
    commands::delete_snapshot,
    commands::commit_changes,
    commands::branch_log,
    commands::update_from_base,
    commands::pull_request,
    commands::create_pull_request,
    commands::set_pull_request_base,
    commands::draft_pull_request,
    commands::draft_commits,
    commands::push_branch,
    commands::fetch_remote,
    commands::compare_base,
    commands::retarget_branch,
    commands::pr_review_comments,
    commands::pr_failed_checks,
    commands::github_image,
    jobs::list_jobs,
    jobs::job_runs,
    jobs::save_job,
    jobs::delete_job,
    jobs::set_job_enabled,
    jobs::run_job_now,
    jobs::dismiss_job_run,
    jobs::next_job_run,
    native::ask_dialog,
    native::show_message,
    native::open_dialog,
    native::save_dialog,
    native::open_url,
    native::reveal_path,
    native::show_notification,
    native::set_badge_count,
    native::set_window_theme,
    native::check_update,
    native::install_update,
];

#[cfg(test)]
mod command_names {
    use std::collections::BTreeSet;

    fn called(source: &str) -> BTreeSet<&str> {
        let parts: Vec<&str> = source.split("(\"").collect();
        parts
            .windows(2)
            .filter(|pair| {
                let before = pair[0];
                before.rfind("call").is_some_and(|at| {
                    let rest = &before[at + 4..];
                    rest.is_empty() || (rest.starts_with('<') && rest.ends_with('>'))
                })
            })
            .filter_map(|pair| pair[1].split('"').next())
            .collect()
    }

    #[test]
    fn the_ui_and_the_demo_name_the_same_commands() {
        let commands: BTreeSet<&str> = super::COMMANDS.iter().copied().collect();
        let api = called(include_str!("../../ui/src/lib/api.ts"));
        assert_eq!(api, commands);
        let demo = include_str!("../../ui/src/demo/main.tsx");
        for case in demo.split("case \"").skip(1) {
            let name = case.split('"').next().unwrap_or_default();
            assert!(
                name.starts_with("plugin:") || commands.contains(name),
                "{name}"
            );
        }
    }
}
