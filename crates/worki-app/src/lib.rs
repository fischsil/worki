//! worki's backend without a window: the commands the UI calls over the WebSocket of ADR 0021,
//! for the desktop app and `worki-server`.

mod accounts;
mod activity;
mod agents;
mod awake;
mod chat_task;
mod commands;
mod delegate;
mod isolation;
mod jobs;
pub mod logging;
mod push;
mod risk;
pub mod rpc;
pub mod runtime;
mod sessions;
mod snippets;
mod workflows;
pub mod ws;

pub type State<'a, T> = &'a T;

use std::any::{Any, TypeId};
use std::collections::HashMap;
use std::sync::{Arc, RwLock};

use serde::Serialize;
use worki_core::ProjectService;
use worki_pty::{SessionHost, SessionInfo, SessionState};

use crate::ws::Events;

pub struct AppState {
    pub projects: Arc<ProjectService>,
    pub sessions: Arc<SessionHost>,
    pub awake: Arc<awake::KeepAwake>,
    pub app: App,
}

impl AppState {
    pub(crate) fn close_sessions(&self, matches: impl Fn(&SessionInfo) -> bool) {
        let mut closing = self.sessions.list();
        closing.retain(matches);
        if closing.is_empty() {
            return;
        }
        for session in &closing {
            if session.kind == worki_pty::SessionKind::Chat {
                sessions::end_remote(self, &session.id);
            }
            self.sessions.close(&session.id).ok();
        }
        rpc::changed(&self.app, &[rpc::Data::Sessions]);
    }
}

pub type CmdResult<T> = std::result::Result<T, String>;

pub fn err(e: impl std::fmt::Display) -> String {
    e.to_string()
}

pub fn err_chain(e: anyhow::Error) -> String {
    format!("{e:#}")
}

/// Runs blocking work off the async runtime, still reporting to the activity it belongs to.
pub fn spawn_traced<T: Send + 'static>(
    f: impl FnOnce() -> T + Send + 'static,
) -> tokio::task::JoinHandle<T> {
    runtime::handle().spawn_blocking(worki_core::trace::carry(f))
}

pub fn pipe_into(command: &str, input: &[u8]) -> std::io::Result<()> {
    use std::io::Write;
    let mut child = std::process::Command::new(command)
        .stdin(std::process::Stdio::piped())
        .spawn()?;
    child
        .stdin
        .take()
        .expect("stdin is piped")
        .write_all(input)?;
    child.wait().map(drop)
}

/// Runs blocking work off the async runtime; errors keep their whole context chain.
pub async fn blocking<T: Send + 'static>(
    f: impl FnOnce() -> anyhow::Result<T> + Send + 'static,
) -> CmdResult<T> {
    spawn_traced(f).await.map_err(err)?.map_err(err_chain)
}

/// The backend: its state, by type, and the events it sends to every connection.
#[derive(Clone)]
pub struct App(Arc<Inner>);

struct Inner {
    states: RwLock<HashMap<TypeId, &'static (dyn Any + Send + Sync)>>,
    events: Events,
}

impl App {
    fn new() -> Self {
        Self(Arc::new(Inner {
            states: RwLock::default(),
            events: Events::default(),
        }))
    }

    /// The backend lives as long as the process, so its state is never dropped.
    pub fn manage<T: Send + Sync + 'static>(&self, state: T) {
        let state: &'static T = Box::leak(Box::new(state));
        self.0
            .states
            .write()
            .unwrap()
            .insert(TypeId::of::<T>(), state);
    }

    pub fn state<T: Send + Sync + 'static>(&self) -> State<'static, T> {
        let state = *self
            .0
            .states
            .read()
            .unwrap()
            .get(&TypeId::of::<T>())
            .unwrap_or_else(|| panic!("{} isn't managed", std::any::type_name::<T>()));
        state.downcast_ref().expect("managed under its own type")
    }

    pub fn events(&self) -> &Events {
        &self.0.events
    }

    pub fn emit(&self, event: &str, payload: impl Serialize) {
        self.0.events.emit(event, payload);
    }
}

/// Opens the data folder's store and starts the backend: sessions, the job scheduler.
pub fn start() -> anyhow::Result<App> {
    let app = App::new();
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
    let handle = app.clone();
    let on_change = awake.clone();
    let sessions = SessionHost::new(Arc::new(move |info: &SessionInfo| {
        on_change.session_changed(info);
        handle.state::<push::Push>().session_changed(&handle, info);
        if matches!(info.state, SessionState::Exited { .. }) {
            handle.state::<delegate::McpLinks>().end(&info.id);
        }
        handle.emit("session-changed", info);
    }));
    app.manage(delegate::McpLinks::default());
    app.manage(activity::Activities::default());
    app.manage(accounts::Logins::default());
    app.manage(sessions::AccountChecks::default());
    app.manage(snippets::Snippets::default());
    app.manage(jobs::JobRuns::default());
    app.manage(workflows::run::Starting::default());
    app.manage(push::Push::default());
    app.manage(AppState {
        projects: Arc::new(projects),
        sessions: Arc::new(sessions),
        awake,
        app: app.clone(),
    });
    jobs::start_scheduler(app.clone());
    Ok(app)
}

/// Ends every session and, if the user asked for it, stops the containers and sandboxes.
pub fn stop_everything(app: &App) {
    let state = app.state::<AppState>();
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

/// Held while the backend runs, so a desktop app and a server never share a data folder.
pub fn lock_data_dir() -> anyhow::Result<std::fs::File> {
    let dir = worki_core::paths::data_dir();
    std::fs::create_dir_all(&dir)?;
    let path = dir.join("backend.lock");
    let file = std::fs::File::create(&path)?;
    file.try_lock().map_err(|_| {
        anyhow::anyhow!(
            "another worki already uses {}; quit it first",
            dir.display()
        )
    })?;
    Ok(file)
}

/// Serves browsers: pages this listener served itself, the shared sign-in token, and only this
/// crate's commands, so a browser never reaches a shell's native ones. Also gives the sign-in link.
pub fn browser_server(
    app: &App,
    address: &str,
    ui: ws::UiFiles,
    clients: Option<ws::Clients>,
) -> anyhow::Result<(
    impl std::future::Future<Output = ()> + Send + 'static,
    String,
)> {
    use anyhow::Context as _;
    let token = ws::browser_token().context("reading the sign-in token")?;
    let server = ws::Server::bind(address, ws::Origins::Same, token.clone(), COMMANDS.to_vec())
        .with_context(|| format!("listening on {address}"))?
        .serving(ui)
        .counting(clients);
    let core = app.clone();
    let handler: ws::Dispatch =
        Arc::new(move |conn, cmd, args| dispatch(core.clone(), conn, cmd, args));
    Ok((
        server.serve(handler, app.events().clone()),
        ws::browser_link(address, &token),
    ))
}

worki_macros::commands![
    activity::activities,
    commands::list_projects,
    commands::add_project,
    commands::add_remote_project,
    commands::create_project,
    commands::project_files,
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
    sessions::save_attachment,
    sessions::answer_chat_permission,
    sessions::chat_image,
    sessions::chat_image_file,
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
    workflows::list_experts,
    workflows::expert_text,
    workflows::save_expert,
    workflows::save_expert_text,
    workflows::delete_expert,
    workflows::list_workflows,
    workflows::save_workflow,
    workflows::delete_workflow,
    workflows::workflow_yaml,
    workflows::parse_workflow_yaml,
    workflows::list_workflow_runs,
    workflows::job_workflow_run,
    workflows::draft_expert,
    workflows::draft_workflow,
    workflows::run_workflow,
    workflows::approve_workflow_run,
    workflows::stop_workflow_run,
    workflows::dismiss_workflow_run,
    push::push_key,
    push::subscribe_push,
    push::unsubscribe_push,
];
