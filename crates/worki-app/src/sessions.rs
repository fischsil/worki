use std::collections::{BTreeMap, HashMap};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Mutex;

use crate::ws::Stream;
use worki_core::launch::{
    acp_mcp_server, chat_history_command, chat_prompt, chat_request, continue_command,
    delete_conversation_command, record_acp_session_command, resumes, session_env, session_request,
    ChatAgent, ClaudeOptions,
};
use worki_core::{
    secrets, AccountSignIn, AgentProfile, AgentSettings, Host, Isolation, JsonObject, Project,
    SavedSession,
};
use worki_isolation::ssh::{Ssh, SshTarget};
use worki_isolation::{LaunchRequest, Outdated, SessionMeta};
use worki_pty::chat::{
    AcpAgent, AcpProtocol, Attachment, ChatProtocol, ChatSetting, ClaudeProtocol, CodexOptions,
    CodexProtocol, PermissionAnswer,
};
use worki_pty::{ChatSpec, OnConversation, SessionInfo, SessionState, SpawnSpec};

use crate::activity::{track, Log, Scope};
use crate::delegate::{start_link, McpLinks};
use crate::{blocking, err, err_chain, App, AppState, CmdResult, State};

#[worki_macros::command]
pub fn list_sessions(state: State<'_, AppState>) -> Vec<SessionInfo> {
    state.sessions.list()
}

/// `profile_id: None` opens a plain shell. Runs inside the project's isolation. `resume_id`
/// reuses a closed session's id, so a Claude session continues its conversation.
#[worki_macros::command]
#[allow(clippy::too_many_arguments)]
pub async fn spawn_session(
    state: State<'_, AppState>,
    project_id: String,
    worktree_path: PathBuf,
    profile_id: Option<String>,
    resume_id: Option<String>,
    prompt: Option<String>,
    cols: u16,
    rows: u16,
) -> CmdResult<SessionInfo> {
    if let Some(id) = &resume_id {
        if state.sessions.list().iter().any(|s| &s.id == id) {
            return Err(format!("session {id} is still open"));
        }
    }
    start_session(
        state,
        project_id,
        worktree_path,
        profile_id,
        resume_id,
        prompt,
        cols,
        rows,
    )
    .await
}

/// Opens the user's own shell in the worktree for its terminal panel: on this Mac outside the
/// worktree's isolation, or on the host of a remote project.
#[worki_macros::command]
pub async fn spawn_worktree_shell(
    state: State<'_, AppState>,
    project_id: String,
    worktree_path: PathBuf,
    cols: u16,
    rows: u16,
) -> CmdResult<SessionInfo> {
    let project = state.projects.project(&project_id).map_err(err)?;
    let isolation = match &project.remote {
        Some(_) => state.projects.isolation_for(&project).map_err(err)?,
        None => Isolation::None,
    };
    let req = session_request(
        None,
        &worktree_path,
        Vec::new(),
        None,
        &ClaudeOptions::default(),
        None,
        false,
    );
    let backend_isolation = isolation.clone();
    let launch = blocking(move || backend_isolation.backend().launch(&req)).await?;
    state
        .sessions
        .spawn(SpawnSpec {
            id: uuid::Uuid::new_v4().to_string(),
            worktree_path,
            profile_id: None,
            title: "Terminal".into(),
            program: launch.program,
            args: launch.args,
            env: launch.env,
            clear_env: launch.clear_env,
            run_as: project.remote.as_ref().map(|r| r.target().display()),
            cwd: project.remote.is_some().then_some(launch.cwd),
            resumable: false,
            panel: true,
            cols,
            rows,
        })
        .map_err(err)
}

/// Starts a session, under `id` when it is one worki ran before and should resume.
#[allow(clippy::too_many_arguments, clippy::too_many_lines)]
async fn start_session(
    state: &AppState,
    project_id: String,
    worktree_path: PathBuf,
    profile_id: Option<String>,
    id: Option<String>,
    prompt: Option<String>,
    cols: u16,
    rows: u16,
) -> CmdResult<SessionInfo> {
    let projects = &state.projects;
    let Prepared {
        project,
        profile,
        isolation,
        id,
        title,
        env,
        remote_control,
        claude_settings,
        token_name,
        login_dir,
        linked_account,
        ..
    } = prepare(
        state,
        &project_id,
        &worktree_path,
        profile_id.as_deref(),
        id,
    )
    .await?;
    let meta = SessionMeta {
        id: id.clone(),
        title: title.clone(),
        profile_id: profile_id.clone(),
    };
    let account_check = AccountCheck::new(
        profile.as_ref(),
        &isolation,
        &worktree_path,
        env.clone(),
        token_name,
        login_dir,
    );
    let mcp = start_link(
        state,
        &project,
        &worktree_path,
        &isolation,
        profile.as_ref(),
        &id,
    )
    .await;
    let req = session_request(
        profile.as_ref(),
        &worktree_path,
        env,
        Some(meta),
        &ClaudeOptions {
            remote_control,
            name: session_name(&project, &worktree_path),
            settings: claude_settings,
        },
        prompt.as_deref(),
        mcp,
    );
    let backend_isolation = isolation.clone();
    let launch = blocking(move || backend_isolation.backend().launch(&req)).await?;

    let remote = project.remote.is_some();
    let resumable = isolation.keeps_sessions_alive();
    let saved = match (&profile, &profile_id) {
        (Some(p), Some(profile_id)) if resumes(p) && !resumable => Some(SavedSession {
            id: id.clone(),
            project_id: project.id.clone(),
            worktree_path: worktree_path.clone(),
            profile_id: profile_id.clone(),
            chat: false,
        }),
        _ => None,
    };
    let info = state
        .sessions
        .spawn(SpawnSpec {
            id,
            worktree_path: worktree_path.clone(),
            profile_id,
            title,
            program: launch.program,
            args: launch.args,
            env: launch.env,
            clear_env: launch.clear_env,
            run_as: (isolation != Isolation::None).then(|| isolation.label()),
            cwd: remote.then_some(launch.cwd),
            resumable,
            panel: false,
            cols,
            rows,
        })
        .map_err(err)?;
    if let Some(saved) = saved {
        if let Err(e) = projects.save_session(saved) {
            tracing::warn!("saving session {}: {e:#}", info.id);
        }
    }
    if let Some(check) = account_check {
        check_account(state, &info.id, check);
    }
    let info = show_linked_account(state, info, linked_account);
    Ok(info)
}

/// How to read who a Claude Code session is signed in as: `claude auth status` where it runs,
/// so it's the account actually in use, with the name the user gave its sign-in token and the
/// account login folder it signs in with.
#[derive(Clone)]
struct AccountCheck {
    isolation: Isolation,
    req: LaunchRequest,
    token_name: Option<String>,
    login_dir: Option<PathBuf>,
}

impl AccountCheck {
    /// `None` for agents other than Claude Code.
    fn new(
        profile: Option<&AgentProfile>,
        isolation: &Isolation,
        worktree: &Path,
        env: Vec<(String, String)>,
        token_name: Option<String>,
        login_dir: Option<PathBuf>,
    ) -> Option<Self> {
        let profile = profile.filter(|p| p.executable() == Some("claude"))?;
        let claude = profile.command.split_whitespace().next()?;
        Some(Self {
            isolation: isolation.clone(),
            req: LaunchRequest {
                cwd: worktree.to_owned(),
                command: Some(format!("exec {claude} auth status --json")),
                interactive: false,
                stdin: false,
                env,
                session: None,
            },
            token_name,
            login_dir,
        })
    }
}

/// Account checks of running sessions by session id, to run again when their account is signed
/// in again ([`recheck_account`]).
#[derive(Default)]
pub struct AccountChecks(Mutex<HashMap<String, AccountCheck>>);

/// Shows on the session the account of worki's own its agent signs in with, which agents whose
/// login worki links don't report themselves.
fn show_linked_account(
    state: &AppState,
    mut info: SessionInfo,
    account: Option<worki_pty::Account>,
) -> SessionInfo {
    if account.is_some() {
        if let Err(e) = state.sessions.set_account(&info.id, account.clone()) {
            tracing::warn!("showing the account of {}: {e:#}", info.id);
        }
        info.account = account;
    }
    info
}

/// Shows on the session who it's signed in as, beside the session so a slow check doesn't hold
/// up its start.
fn check_account(state: &AppState, id: &str, check: AccountCheck) {
    let checks = state.app.state::<AccountChecks>();
    checks
        .0
        .lock()
        .unwrap()
        .insert(id.to_owned(), check.clone());
    run_check(&state.app, id, check);
}

/// Checks the running sessions that sign in with the account login folder `dir` again.
pub fn recheck_account(app: &App, dir: &Path) {
    let running: Vec<String> = app
        .state::<AppState>()
        .sessions
        .list()
        .into_iter()
        .filter(|s| s.state == SessionState::Running)
        .map(|s| s.id)
        .collect();
    let state = app.state::<AccountChecks>();
    let due: Vec<(String, AccountCheck)> = {
        let mut checks = state.0.lock().unwrap();
        checks.retain(|id, _| running.contains(id));
        checks
            .iter()
            .filter(|(_, check)| check.login_dir.as_deref() == Some(dir))
            .map(|(id, check)| (id.clone(), check.clone()))
            .collect()
    };
    for (id, check) in due {
        run_check(app, &id, check);
    }
}

fn run_check(app: &App, id: &str, check: AccountCheck) {
    let (app, id) = (app.clone(), id.to_owned());
    crate::runtime::spawn(async move {
        match read_account(&check.isolation, &check.req, check.token_name).await {
            Ok(account) => {
                app.state::<AppState>()
                    .sessions
                    .set_account(&id, account)
                    .ok();
            }
            Err(e) => tracing::warn!("checking the account of session {id}: {e}"),
        }
    });
}

async fn read_account(
    isolation: &Isolation,
    req: &LaunchRequest,
    token_name: Option<String>,
) -> CmdResult<Option<worki_pty::Account>> {
    let status = run_captured_in(isolation, req.clone()).await?;
    let mut account = crate::agents::account_from_auth_status(&status);
    if let Some(account) = account.as_mut().filter(|a| a.token) {
        account.token_name = token_name;
    }
    Ok(account)
}

fn captured(cwd: impl Into<PathBuf>, command: impl Into<String>) -> LaunchRequest {
    LaunchRequest {
        cwd: cwd.into(),
        command: Some(command.into()),
        interactive: false,
        stdin: false,
        env: Vec::new(),
        session: None,
    }
}

/// Runs `req` in `isolation` and returns what it printed.
async fn run_captured_in(isolation: &Isolation, req: LaunchRequest) -> CmdResult<String> {
    let isolation = isolation.clone();
    let launch = blocking(move || isolation.backend().launch(&req)).await?;
    worki_core::setup::run_captured(launch).await.map_err(err)
}

/// Refuses to start a session on `account`'s login when it signs in as someone else than the
/// account, asked from inside the worktree's environment, where the login is. When that can't be
/// told (no network, an expired token), the session starts.
async fn verify_login(
    state: &AppState,
    isolation: &Isolation,
    worktree: &Path,
    account: &str,
) -> CmdResult<()> {
    let req = captured(worktree, worki_core::agents::LOGIN_PROFILE_SCRIPT);
    let profile = match run_captured_in(isolation, req).await {
        Ok(out) => serde_json::from_str(out.trim()).unwrap_or_default(),
        Err(e) => {
            tracing::warn!("checking who account {account} signs in as: {e}");
            return Ok(());
        }
    };
    state.projects.verify_login(account, &profile).map_err(err)
}

/// What starting any session in a worktree needs: the agent, the isolation (checked, with the
/// agent installed and access granted) and the environment.
/// `project/worktree`, or the project's name for its main checkout.
fn session_name(project: &Project, worktree_path: &Path) -> String {
    let folder = worktree_path
        .file_name()
        .map(|f| f.to_string_lossy().into_owned())
        .unwrap_or_default();
    if folder.is_empty() || worki_isolation::same_dir(worktree_path, &project.repo_path) {
        project.name.clone()
    } else {
        format!("{}/{folder}", project.name)
    }
}

pub(crate) struct Prepared {
    project: Project,
    profile: Option<AgentProfile>,
    pub isolation: Isolation,
    id: String,
    title: String,
    pub env: Vec<(String, String)>,
    pub confined: bool,
    remote_control: bool,
    /// Claude Code settings for the session: the user's in isolated environments, else none.
    claude_settings: JsonObject,
    /// The name the user gave the sign-in token the session gets, if any.
    token_name: Option<String>,
    /// The account login folder the session signs in with, if it has one.
    login_dir: Option<PathBuf>,
    /// The account of worki's own the agent signs in with, for agents whose login worki links.
    linked_account: Option<worki_pty::Account>,
}

/// Names of the events the session start sends; `ui/src/lib/events.ts` has the same.
pub mod events {
    pub const AGENT_INSTALLED: &str = "agent-installed";
    pub const AGENT_SIGN_IN: &str = "agent-sign-in";
    pub const AGENT_SIGNED_IN: &str = "agent-signed-in";
}

/// Lets the worktree offer a snapshot after its agent was installed into its environment.
#[derive(Clone, serde::Serialize)]
#[serde(rename_all = "camelCase")]
struct AgentInstalled {
    project_id: String,
    worktree_path: PathBuf,
    agent: String,
}

/// Gets the profile's agent ready where the worktree's agents run: installed (offering a
/// snapshot when that was into a container or sandbox), its trust question answered in an
/// isolated environment, and Codex signed in there.
async fn ready_agent(
    state: &AppState,
    project: &Project,
    worktree: &Path,
    isolation: &Isolation,
    profile: &AgentProfile,
    log: &Log,
) -> CmdResult<()> {
    let Some(executable) = profile.executable() else {
        return Ok(());
    };
    if *isolation == Isolation::None {
        return Ok(());
    }
    let projects = &state.projects;
    let instance = projects
        .agent_instance(project, worktree, isolation)
        .await
        .map_err(err)?;
    let agent = profile.name.clone();
    log.step(format!("Checking {agent} is installed…"));
    let installed = projects
        .ensure_agent(instance.clone(), isolation, executable, {
            let log = log.clone();
            move |line| log.line(line)
        })
        .await
        .map_err(err)?;
    if installed && isolation.is_container() {
        let event = AgentInstalled {
            project_id: project.id.clone(),
            worktree_path: worktree.to_owned(),
            agent: agent.clone(),
        };
        state.app.emit(events::AGENT_INSTALLED, event);
    }
    if isolation.is_container() {
        projects
            .link_agent_dir(instance.as_ref(), executable)
            .await
            .map_err(err)?;
    } else if isolation.is_confined() {
        log.step(format!("Trusting the worktree for {agent}…"));
        projects
            .trust_worktree(instance.clone(), executable, &project.repo_path, worktree)
            .await
            .map_err(err)?;
    }
    if isolation.is_confined() && ChatAgent::of(profile) == Some(ChatAgent::Codex) {
        crate::agents::sign_in_codex(state, instance, worktree, &agent).await?;
    }
    Ok(())
}

/// Gets the worktree's environment and agent ready for a session, as an activity.
pub(crate) async fn prepare(
    state: &AppState,
    project_id: &str,
    worktree_path: &Path,
    profile_id: Option<&str>,
    id: Option<String>,
) -> CmdResult<Prepared> {
    let settings = state.projects.agent_settings().map_err(err)?;
    let profile = profile_id
        .map(|id| {
            settings
                .profile(id)
                .cloned()
                .ok_or_else(|| format!("unknown agent profile {id}"))
        })
        .transpose()?;
    let name = profile.as_ref().map_or("shell", |p| p.name.as_str());
    let title = format!("Start {name}");
    let scope = Scope::worktree(worktree_path).in_project(project_id);
    track(state.app.clone(), title, scope, |log| {
        prepare_steps(state, project_id, worktree_path, settings, profile, id, log)
    })
    .await
}

#[allow(clippy::too_many_lines)]
async fn prepare_steps(
    state: &AppState,
    project_id: &str,
    worktree_path: &Path,
    settings: AgentSettings,
    profile: Option<AgentProfile>,
    id: Option<String>,
    log: Log,
) -> CmdResult<Prepared> {
    let projects = &state.projects;
    let project = projects.project(project_id).map_err(err)?;

    let isolation = projects
        .isolation_for_worktree(&project, worktree_path)
        .map_err(err)?;
    isolation.validate().map_err(err)?;

    if isolation != Isolation::None {
        log.step(format!("Checking {} is ready…", isolation.label()));
        let check = isolation.clone();
        blocking(move || check.backend().ready()).await?;
    }

    let in_use =
        state.sessions.list().iter().any(|s| {
            s.worktree_path == worktree_path && s.state == SessionState::Running && !s.panel
        });
    let outdated = if in_use {
        Outdated::Refuse
    } else {
        Outdated::Replace
    };
    if isolation.is_container() {
        log.step("Getting the worktree's container ready…");
    }
    let (_, home) = projects
        .grant_access_with(&project, Some(worktree_path), outdated)
        .await
        .map_err(err)?;
    let account = home
        .as_ref()
        .filter(|h| h.login_dir.is_some())
        .and_then(|h| h.account.as_deref());
    let verify = async {
        match account {
            Some(account) => {
                log.step("Checking who the account signs in as…");
                verify_login(state, &isolation, worktree_path, account).await
            }
            None => Ok(()),
        }
    };
    let ready = async {
        match &profile {
            Some(p) => ready_agent(state, &project, worktree_path, &isolation, p, &log).await,
            None => Ok(()),
        }
    };
    tokio::try_join!(verify, ready)?;
    let executable = profile.as_ref().and_then(AgentProfile::executable);
    let is_claude = executable == Some("claude");
    let mac_token = if is_claude && home.is_none() {
        projects
            .mac_claude_token(&project, &isolation)
            .map_err(err)?
    } else {
        None
    };
    let with_token = mac_token.is_some()
        || home
            .as_ref()
            .is_some_and(|h| h.sign_in == AccountSignIn::Token);

    let id = id.unwrap_or_else(|| uuid::Uuid::new_v4().to_string());
    let title = profile
        .as_ref()
        .map(|p| p.name.clone())
        .unwrap_or_else(|| "Shell".into());
    let mut env = session_env(&id, worktree_path);
    env.extend(
        projects
            .secret_env(Some(&project.id), &isolation)
            .map_err(err)?,
    );
    let linked_account = match profile.as_ref().and_then(AgentProfile::executable) {
        Some(executable) => projects
            .linked_account(&project, &isolation, executable)
            .map_err(err)?
            .map(|a| worki_pty::Account {
                email: a.email,
                plan: a.plan,
                organization: a.organization,
                ..Default::default()
            }),
        None => None,
    };
    if let Some(home) = &home {
        if let Some(secret) = worki_core::agents::claude_sign_in_secret() {
            match home.sign_in {
                AccountSignIn::Session => {}
                AccountSignIn::Folder => {
                    env.retain(|(name, _)| name != secret);
                    // The login is the account's, shared with its other projects: switching it
                    // from one session would switch them all. Sign in again under Settings ›
                    // Accounts instead.
                    env.extend(
                        ["DISABLE_LOGIN_COMMAND", "DISABLE_LOGOUT_COMMAND"]
                            .map(|var| (var.to_owned(), "1".to_owned())),
                    );
                }
                AccountSignIn::Token => {
                    env.retain(|(name, _)| name != secret);
                    let token = home
                        .account
                        .as_deref()
                        .and_then(|a| secrets::account_token(a, secret))
                        .ok_or("This project signs in with its account's token, but none is stored. Add it in the project's settings.")?;
                    env.push((secret.to_owned(), token));
                }
            }
        }
    }
    if let (Some(token), Some(secret)) = (mac_token, worki_core::agents::claude_sign_in_secret()) {
        env.retain(|(name, _)| name != secret);
        env.push((secret.to_owned(), token));
    }
    let login_dir = home.and_then(|h| h.login_dir);
    let confined = isolation.is_confined();
    let token_name = env
        .iter()
        .find_map(|(_, value)| settings.token_names.get(&secrets::fingerprint(value)))
        .cloned();
    let remote_control = match executable {
        Some("claude") => settings.remote_control && !with_token,
        Some("codex") => settings.codex_remote_control,
        // agy exits at once when asked for Remote Control while signing in with an API key.
        Some("agy") => settings.agy_remote_control && !worki_core::agents::has_gemini_api_key(&env),
        _ => false,
    };
    if remote_control && is_claude {
        log.step("Allowing Remote Control…");
        allow_remote_control(&isolation).await;
    }
    Ok(Prepared {
        project,
        profile,
        isolation,
        id,
        title,
        env,
        confined,
        remote_control,
        claude_settings: if confined {
            settings.claude_settings
        } else {
            JsonObject::new()
        },
        token_name,
        login_dir,
        linked_account,
    })
}

/// Starts the agent sessions that were open when worki last quit again, all at once, resuming
/// their conversations.
#[worki_macros::command]
pub async fn restore_agent_sessions(
    app: App,
    state: State<'_, AppState>,
) -> CmdResult<RestoreReport> {
    static RESTORED: AtomicBool = AtomicBool::new(false);
    if RESTORED.swap(true, Ordering::SeqCst) {
        return Ok(RestoreReport::default());
    }
    let saved = state.projects.saved_sessions().map_err(err)?;
    let profiles = state.projects.agent_settings().map_err(err)?.profiles;
    let running = state.sessions.list();
    let mut report = RestoreReport::default();
    let mut tasks = Vec::new();
    for s in saved {
        if running.iter().any(|r| r.id == s.id) {
            continue;
        }
        let project = match state.projects.project(&s.project_id) {
            Ok(p) if p.remote.is_some() || s.worktree_path.is_dir() => p,
            _ => {
                state.projects.forget_session(&s.id).ok();
                continue;
            }
        };
        let main = project.is_main_checkout(&s.worktree_path);
        let agent = profiles
            .iter()
            .find(|p| p.id == s.profile_id)
            .map_or(s.profile_id.as_str(), |p| p.name.as_str());
        let place = if main {
            format!("{} (main checkout)", project.name)
        } else {
            session_name(&project, &s.worktree_path)
        };
        let user_isolation = matches!(
            state
                .projects
                .isolation_for_worktree(&project, &s.worktree_path),
            Ok(Isolation::MacUser { .. })
        );
        if main && user_isolation {
            state.projects.forget_session(&s.id).ok();
            report.failed.push(format!(
                "{agent} in {place}: {}",
                worki_isolation::main_checkout_refused(&s.worktree_path)
            ));
            continue;
        }
        let label = format!("{agent} in {place}");
        let app = app.clone();
        tasks.push(crate::runtime::spawn(async move {
            let state = app.state::<AppState>();
            let id = s.id.clone();
            let started = if s.chat {
                continue_chat(state, &project, s.worktree_path, s.profile_id, s.id).await
            } else {
                start_session(
                    state,
                    s.project_id,
                    s.worktree_path,
                    Some(s.profile_id),
                    Some(s.id),
                    None,
                    120,
                    32,
                )
                .await
            };
            started
                .map(drop)
                .inspect_err(|e| tracing::warn!("resuming session {id}: {e}"))
                .map_err(|e| format!("{label}: {e}"))
        }));
    }
    for task in tasks {
        match task.await.map_err(err).and_then(|r| r) {
            Ok(()) => report.started += 1,
            Err(e) => report.failed.push(e),
        }
    }
    Ok(report)
}

#[derive(Default, serde::Serialize)]
pub struct RestoreReport {
    started: usize,
    failed: Vec<String>,
}

/// The kept-alive remote session behind `info`, if it has one.
fn remote_of(state: &AppState, info: &SessionInfo) -> Option<Ssh> {
    if !info.resumable {
        return None;
    }
    match state.projects.host_for_path(&info.worktree_path).ok()? {
        Host::Ssh(target) => Some(Ssh::new(target, true)),
        Host::Local => None,
    }
}

fn session_info(state: &AppState, id: &str) -> CmdResult<SessionInfo> {
    state
        .sessions
        .list()
        .into_iter()
        .find(|s| s.id == id)
        .ok_or_else(|| format!("no session {id}"))
}

fn attach_spec(
    host: &Ssh,
    project: &Project,
    info: SessionInfo,
    cols: u16,
    rows: u16,
) -> SpawnSpec {
    let launch = host.attach_launch(&info.id);
    SpawnSpec {
        id: info.id,
        worktree_path: info.worktree_path,
        profile_id: info.profile_id,
        title: info.title,
        program: launch.program,
        args: launch.args,
        env: launch.env,
        clear_env: false,
        run_as: project.remote.as_ref().map(|r| r.target().display()),
        cwd: Some(launch.cwd),
        resumable: true,
        panel: info.panel,
        cols,
        rows,
    }
}

/// Attaches again to a kept-alive remote session after its connection ended.
#[worki_macros::command]
pub async fn reconnect_session(
    state: State<'_, AppState>,
    id: String,
    cols: u16,
    rows: u16,
) -> CmdResult<SessionInfo> {
    let info = session_info(state, &id)?;
    let host = remote_of(state, &info).ok_or("this session can't be reconnected")?;
    let project = project_for(state, &info.worktree_path)?;
    if info.kind == worki_pty::SessionKind::Chat {
        let profile_id = info.profile_id.clone().ok_or("this chat has no agent")?;
        return continue_chat(state, &project, info.worktree_path, profile_id, id).await;
    }
    let (host, exists) = crate::spawn_traced(move || {
        let exists = host.session_exists(&id);
        (host, exists)
    })
    .await
    .map_err(err)?;
    if !exists {
        return Err("The session has ended on the host.".into());
    }
    let info = state
        .sessions
        .spawn(attach_spec(&host, &project, info, cols, rows))
        .map_err(err)?;
    relink(state, &project, &info).await;
    Ok(info)
}

/// Starts the link to worki's MCP server again for a remote session worki attached to again;
/// the agent kept running and finds the same pipes.
async fn relink(state: &AppState, project: &Project, info: &SessionInfo) {
    let settings = state.projects.agent_settings().ok();
    let profile = info
        .profile_id
        .as_deref()
        .and_then(|id| settings.as_ref()?.profile(id).cloned());
    let Ok(isolation) = state
        .projects
        .isolation_for_worktree(project, &info.worktree_path)
    else {
        return;
    };
    start_link(
        state,
        project,
        &info.worktree_path,
        &isolation,
        profile.as_ref(),
        &info.id,
    )
    .await;
}

fn project_for(state: &AppState, path: &Path) -> CmdResult<Project> {
    state
        .projects
        .list_projects()
        .map_err(err)?
        .into_iter()
        .find(|p| p.contains(path))
        .ok_or_else(|| format!("no project contains {}", path.display()))
}

/// Picks up sessions still running on remote hosts (after worki restarted or lost the
/// connection) and attaches to them. Returns how many were attached.
#[worki_macros::command]
pub async fn restore_remote_sessions(state: State<'_, AppState>) -> CmdResult<usize> {
    let projects: Vec<Project> = state
        .projects
        .list_projects()
        .map_err(err)?
        .into_iter()
        .filter(|p| p.remote.as_ref().is_some_and(|r| r.keep_alive))
        .collect();
    let mut hosts: Vec<SshTarget> = projects
        .iter()
        .filter_map(|p| p.remote.as_ref().map(|r| r.target()))
        .collect();
    hosts.sort_by_key(|t| t.display());
    hosts.dedup();

    let mut attached = 0;
    for target in hosts {
        let host_name = target.display();
        let host = Ssh::new(target.clone(), true);
        let (host, found) = match crate::spawn_traced(move || {
            let found = host.sessions();
            (host, found)
        })
        .await
        {
            Ok((host, Ok(found))) => (host, found),
            Ok((_, Err(e))) => {
                tracing::warn!("listing sessions on {host_name}: {e:#}");
                continue;
            }
            Err(e) => return Err(err(e)),
        };
        let current = state.sessions.list();
        for remote in found {
            if remote.chat
                || current
                    .iter()
                    .any(|s| s.id == remote.id && s.state == SessionState::Running)
            {
                continue;
            }
            let Some(project) = projects.iter().find(|p| {
                p.remote.as_ref().is_some_and(|r| r.target() == target)
                    && p.contains(&remote.worktree)
            }) else {
                continue;
            };
            let info = SessionInfo {
                id: remote.id,
                kind: worki_pty::SessionKind::Terminal,
                worktree_path: remote.worktree,
                profile_id: remote.profile_id,
                title: remote.title,
                run_as: None,
                resumable: true,
                panel: false,
                state: SessionState::Running,
                activity: worki_pty::Activity::Idle,
                attention: None,
                turns_ended: 0,
                usage: Vec::new(),
                agent: Default::default(),
                account: None,
                size: None,
                created_at: 0,
                state_since: 0,
            };
            if let Ok(info) = state
                .sessions
                .spawn(attach_spec(&host, project, info, 120, 32))
            {
                relink(state, project, &info).await;
                attached += 1;
            }
        }
    }
    Ok(attached)
}

/// Continues the chat `id`: attaches to its agent when that kept running on the host (see
/// [`run_chat`]), else ends what is left of it there and resumes the conversation. Fails without
/// changing anything when the host can't be reached, so a later try can still attach.
async fn continue_chat(
    state: &AppState,
    project: &Project,
    worktree: PathBuf,
    profile_id: String,
    id: String,
) -> CmdResult<SessionInfo> {
    let kept_alive = state
        .projects
        .isolation_for_worktree(project, &worktree)
        .is_ok_and(|isolation| isolation.keeps_sessions_alive());
    if let Some(remote) = project.remote.as_ref().filter(|_| kept_alive) {
        let host = Ssh::new(remote.target(), true);
        let chat = id.clone();
        let (host, running) = crate::spawn_traced(move || {
            let running = chat_journal(&chat)
                .is_file()
                .then(|| host.chat_running(&chat));
            (host, running)
        })
        .await
        .map_err(err)?;
        if running.transpose().map_err(err_chain)? == Some(true) {
            let attached = run_chat(
                state,
                project.id.clone(),
                worktree.clone(),
                profile_id.clone(),
                Some(id.clone()),
                true,
            )
            .await;
            match attached {
                Ok(info) => return Ok(info),
                Err(e) => tracing::warn!("attaching to chat {id}: {e}; resuming it instead"),
            }
        }
        let chat = id.clone();
        crate::spawn_traced(move || end_remote_on(&host, &chat))
            .await
            .map_err(err)?;
    }
    run_chat(
        state,
        project.id.clone(),
        worktree,
        profile_id,
        Some(id),
        false,
    )
    .await
}

/// Ends the session's remote side too, for kept-alive sessions.
pub(crate) fn end_remote(state: &AppState, id: &str) {
    let Some(host) = session_info(state, id)
        .ok()
        .and_then(|info| remote_of(state, &info))
    else {
        return;
    };
    let id = id.to_owned();
    std::thread::spawn(move || end_remote_on(&host, &id));
}

fn end_remote_on(host: &Ssh, id: &str) {
    if let Err(e) = host.kill_session(id) {
        tracing::warn!("ending remote session {id}: {e:#}");
    }
    std::fs::remove_file(chat_journal(id)).ok();
}

/// Starts an agent as a chat instead of in a terminal. Its output (see `attach_session`) is one
/// chat event as JSON per line. `resume_id` continues a closed chat's conversation.
#[worki_macros::command]
pub async fn spawn_chat_session(
    state: State<'_, AppState>,
    project_id: String,
    worktree_path: PathBuf,
    profile_id: String,
    resume_id: Option<String>,
) -> CmdResult<SessionInfo> {
    if let Some(id) = &resume_id {
        if state.sessions.list().iter().any(|s| &s.id == id) {
            return Err(format!("session {id} is still open"));
        }
    }
    start_chat(state, project_id, worktree_path, profile_id, resume_id).await
}

/// Starts a chat, under `id` when it continues a conversation worki ran before.
pub(crate) async fn start_chat(
    state: &AppState,
    project_id: String,
    worktree_path: PathBuf,
    profile_id: String,
    id: Option<String>,
) -> CmdResult<SessionInfo> {
    run_chat(state, project_id, worktree_path, profile_id, id, false).await
}

/// Starts a chat, or with `reattach` attaches to the kept-alive remote chat `id` whose agent
/// kept running.
#[allow(clippy::too_many_lines)]
async fn run_chat(
    state: &AppState,
    project_id: String,
    worktree_path: PathBuf,
    profile_id: String,
    id: Option<String>,
    reattach: bool,
) -> CmdResult<SessionInfo> {
    let resuming = id.is_some();
    let Prepared {
        project,
        profile,
        isolation,
        id,
        title,
        env,
        confined,
        remote_control,
        claude_settings,
        token_name,
        login_dir,
        linked_account,
    } = prepare(state, &project_id, &worktree_path, Some(&profile_id), id).await?;
    let profile = profile.ok_or("pick an agent to chat with")?;
    let claude = ClaudeOptions {
        remote_control,
        name: session_name(&project, &worktree_path),
        settings: claude_settings,
    };
    let account_check = AccountCheck::new(
        Some(&profile),
        &isolation,
        &worktree_path,
        env.clone(),
        token_name,
        login_dir,
    );
    // Signing in with a key changes how agy's ACP server signs in from then on, in the home it
    // runs in: in a container that's the container's own, never the Mac's. An account's login
    // goes first.
    let with_api_key = isolation.is_container()
        && profile.executable() == Some("agy")
        && worki_core::agents::has_gemini_api_key(&env)
        && linked_account.is_none();
    let mcp = start_link(
        state,
        &project,
        &worktree_path,
        &isolation,
        Some(&profile),
        &id,
    )
    .await;
    let (agent, mut req) = chat_request(&profile, &worktree_path, env, &id, &claude, mcp, confined)
        .ok_or_else(|| {
            format!(
                "{} can't run as a chat yet; start it in a terminal",
                profile.name
            )
        })?;
    req.session = Some(SessionMeta {
        id: id.clone(),
        title: title.clone(),
        profile_id: Some(profile_id.clone()),
    });
    let keeps_running = isolation.keeps_sessions_alive();
    let launch = match (reattach, project.remote.as_ref()) {
        (true, Some(remote)) if keeps_running => {
            Ssh::new(remote.target(), true).chat_attach_launch(&id)
        }
        (true, _) => return Err("this chat can't be attached to".into()),
        (false, _) => {
            let backend_isolation = isolation.clone();
            blocking(move || backend_isolation.backend().launch(&req)).await?
        }
    };
    let protocol: Box<dyn ChatProtocol> = match (agent, acp_agent(agent)) {
        (_, Some(acp)) => {
            let mut protocol =
                AcpProtocol::new(acp, isolation.agent_path(&worktree_path).to_string_lossy())
                    .with_rules(chat_prompt(mcp));
            if isolation.is_container() {
                protocol = protocol.in_container();
            }
            if with_api_key {
                protocol = protocol.with_auth("gemini-api-key");
            }
            if mcp {
                protocol = protocol.with_mcp_server(acp_mcp_server(&id));
            }
            Box::new(protocol)
        }
        (ChatAgent::Codex, None) => Box::new(CodexProtocol::new(
            id.clone(),
            CodexOptions {
                developer_instructions: Some(chat_prompt(mcp)),
                confined,
                remote_control,
            },
        )),
        (_, None) => Box::new(ClaudeProtocol::new(id.clone()).with_remote_control(remote_control)),
    };
    let transcript = if resuming && !reattach {
        Some(read_transcript(&isolation, &worktree_path, agent, &id).await)
    } else {
        None
    };
    let info = state
        .sessions
        .spawn_chat(ChatSpec {
            id: id.clone(),
            worktree_path: worktree_path.clone(),
            profile_id: Some(profile_id.clone()),
            title,
            program: launch.program,
            args: launch.args,
            env: launch.env,
            clear_env: launch.clear_env,
            run_as: (isolation != Isolation::None).then(|| isolation.label()),
            cwd: project.remote.is_some().then_some(launch.cwd),
            protocol,
            transcript,
            journal: keeps_running.then(|| chat_journal(&id)),
            reattach,
            on_conversation: acp_agent(agent).map(|_| {
                record_acp_session(agent, isolation.clone(), worktree_path.clone(), id.clone())
            }),
        })
        .map_err(err)?;
    if let Some(check) = account_check {
        check_account(state, &info.id, check);
    }
    let info = show_linked_account(state, info, linked_account);
    let saved = SavedSession {
        id,
        project_id: project.id,
        worktree_path,
        profile_id,
        chat: true,
    };
    if let Err(e) = state.projects.save_session(saved) {
        tracing::warn!("saving session {}: {e:#}", info.id);
    }
    Ok(info)
}

/// Where worki records what it asked of a kept-alive chat's agent, to catch up after a restart.
fn chat_journal(id: &str) -> PathBuf {
    worki_core::paths::data_dir()
        .join("chats")
        .join(format!("{}.jsonl", worki_core::paths::slug(id)))
}

/// The command that continues the agent session `id` in the user's own terminal, in the
/// isolation it ran in (see `continue_command`).
#[worki_macros::command]
pub fn session_continue_command(state: State<'_, AppState>, id: String) -> CmdResult<String> {
    let (worktree, profile_id) = match state.sessions.list().into_iter().find(|s| s.id == id) {
        Some(info) => (info.worktree_path, info.profile_id),
        None => {
            let saved = state.projects.saved_sessions().map_err(err)?;
            let s = saved
                .into_iter()
                .find(|s| s.id == id)
                .ok_or_else(|| format!("no session {id}"))?;
            (s.worktree_path, Some(s.profile_id))
        }
    };
    let projects = &state.projects;
    let profile_id = profile_id.ok_or("a shell has no conversation")?;
    let profile = projects
        .agent_settings()
        .map_err(err)?
        .profile(&profile_id)
        .cloned()
        .ok_or_else(|| format!("unknown agent profile {profile_id}"))?;
    let agent = ChatAgent::of(&profile).ok_or_else(|| {
        format!(
            "{} conversations can't be continued outside worki",
            profile.name
        )
    })?;
    let project = projects
        .list_projects()
        .map_err(err)?
        .into_iter()
        .find(|p| p.contains(&worktree))
        .ok_or("the session's project is gone")?;
    let isolation = projects
        .isolation_for_worktree(&project, &worktree)
        .map_err(err)?;
    Ok(continue_command(&isolation, &worktree, agent, &id))
}

/// The ACP agent `agent` is, for those that speak ACP.
pub(crate) fn acp_agent(agent: ChatAgent) -> Option<AcpAgent> {
    match agent {
        ChatAgent::Antigravity => Some(AcpAgent::Antigravity),
        ChatAgent::Grok => Some(AcpAgent::Grok),
        ChatAgent::Claude | ChatAgent::Codex => None,
    }
}

/// Records the ACP agent's conversation id for chat `id` where it runs, so the chat can continue
/// later.
fn record_acp_session(
    agent: ChatAgent,
    isolation: Isolation,
    worktree: PathBuf,
    id: String,
) -> OnConversation {
    Box::new(move |acp_session| {
        let req = captured(
            worktree.clone(),
            record_acp_session_command(agent, &id, acp_session),
        );
        let (isolation, id) = (isolation.clone(), id.clone());
        crate::runtime::spawn(async move {
            if let Err(e) = run_captured_in(&isolation, req).await {
                tracing::warn!("recording the chat session of {id}: {e}");
            }
        });
    })
}

/// Closes and forgets each conversation's session, then deletes what its agent saved, where it
/// ran: one command per worktree. A conversation whose environment is gone can't be reached
/// and stays.
pub(crate) async fn discard_conversations(
    state: &AppState,
    conversations: Vec<worki_core::Conversation>,
) {
    state.close_sessions(|s| conversations.iter().any(|c| c.session_id == s.id));
    let ids: Vec<&str> = conversations
        .iter()
        .map(|c| c.session_id.as_str())
        .collect();
    if let Err(e) = state.projects.forget_sessions(&ids) {
        tracing::warn!("forgetting deleted conversations: {e:#}");
    }
    let Ok(settings) = state.projects.agent_settings() else {
        return;
    };
    let mut by_place: BTreeMap<(&str, &Path), Vec<String>> = BTreeMap::new();
    for c in &conversations {
        if let Some(agent) = settings.profile(&c.profile_id).and_then(ChatAgent::of) {
            by_place
                .entry((&c.project_id, &c.worktree))
                .or_default()
                .push(delete_conversation_command(agent, &c.session_id));
        }
    }
    for ((project_id, worktree), commands) in by_place {
        let isolation = state
            .projects
            .project(project_id)
            .and_then(|p| state.projects.isolation_for_worktree(&p, worktree));
        let result = match isolation {
            Ok(isolation) => run_captured_in(&isolation, captured(worktree, commands.join("; ")))
                .await
                .map(drop),
            Err(e) => Err(format!("{e:#}")),
        };
        if let Err(e) = result {
            tracing::warn!("deleting conversations in {}: {e}", worktree.display());
        }
    }
}

/// The transcript the agent saved for a conversation, read where the agent runs. Empty when
/// there is none or it can't be read; the chat then starts without its earlier messages.
async fn read_transcript(
    isolation: &Isolation,
    worktree: &Path,
    agent: ChatAgent,
    id: &str,
) -> String {
    let req = captured(worktree, chat_history_command(agent, id));
    let isolation = isolation.clone();
    let launch = match blocking(move || isolation.backend().launch(&req)).await {
        Ok(launch) => launch,
        Err(e) => {
            tracing::warn!("reading the transcript of {id}: {e}");
            return String::new();
        }
    };
    worki_core::setup::run_captured(launch)
        .await
        .inspect_err(|e| tracing::warn!("reading the transcript of {id}: {e:#}"))
        .unwrap_or_default()
}

/// Something the user attaches: a file worki reads, or an image pasted from the clipboard.
#[derive(serde::Deserialize)]
#[serde(
    tag = "kind",
    rename_all = "camelCase",
    rename_all_fields = "camelCase"
)]
pub enum AttachmentInput {
    File {
        path: PathBuf,
    },
    Image {
        name: String,
        media_type: String,
        data: String,
    },
}

#[worki_macros::command]
pub async fn send_chat_message(
    state: State<'_, AppState>,
    id: String,
    text: String,
    attachments: Vec<AttachmentInput>,
) -> CmdResult<()> {
    let attachments = blocking(move || {
        attachments
            .into_iter()
            .map(|a| match a {
                AttachmentInput::File { path } => Attachment::from_path(&path),
                AttachmentInput::Image {
                    name,
                    media_type,
                    data,
                } => Attachment::image(name, media_type, data),
            })
            .collect::<anyhow::Result<Vec<_>>>()
    })
    .await?;
    state
        .sessions
        .send_message(&id, &text, &attachments)
        .map_err(err)
}

#[worki_macros::command]
pub fn answer_chat_permission(
    state: State<'_, AppState>,
    id: String,
    request_id: String,
    answer: PermissionAnswer,
) -> CmdResult<()> {
    state
        .sessions
        .answer_permission(&id, &request_id, &answer)
        .map_err(err)
}

#[worki_macros::command]
pub async fn change_chat_setting(
    state: State<'_, AppState>,
    id: String,
    setting: ChatSetting,
) -> CmdResult<()> {
    if setting == ChatSetting::RemoteControl(true) {
        let settings = state.projects.agent_settings().map_err(err)?;
        let is_claude = |s: &SessionInfo| {
            let profile = s.profile_id.as_deref().and_then(|id| settings.profile(id));
            profile.and_then(AgentProfile::executable) == Some("claude")
        };
        let session = state.sessions.list().into_iter().find(|s| s.id == id);
        if let Some(session) = session.filter(is_claude) {
            let path = &session.worktree_path;
            let project = project_for(state, path)?;
            let isolation = state
                .projects
                .isolation_for_worktree(&project, path)
                .map_err(err)?;
            allow_remote_control(&isolation).await;
        }
    }
    state.sessions.change_setting(&id, &setting).map_err(err)
}

/// Failing only means Remote Control may not connect, which the session shows, so it doesn't
/// stop the session from starting.
async fn allow_remote_control(isolation: &Isolation) {
    let isolation = isolation.clone();
    if let Err(e) = blocking(move || isolation.allow_remote_control()).await {
        tracing::warn!("allowing Remote Control: {e}");
    }
}

#[worki_macros::command]
pub fn stop_chat_tasks(
    state: State<'_, AppState>,
    id: String,
    task_ids: Vec<String>,
) -> CmdResult<()> {
    state.sessions.stop_tasks(&id, &task_ids).map_err(err)
}

#[worki_macros::command]
pub fn background_chat_commands(state: State<'_, AppState>, id: String) -> CmdResult<()> {
    state.sessions.background(&id).map_err(err)
}

#[worki_macros::command]
pub fn chat_image(state: State<'_, AppState>, id: String, image: usize) -> CmdResult<String> {
    state.sessions.chat_image(&id, image).map_err(err)
}

#[worki_macros::command]
pub fn interrupt_chat(state: State<'_, AppState>, id: String) -> CmdResult<()> {
    state.sessions.interrupt(&id).map_err(err)
}

/// Streams the session's replay buffer followed by live output as raw bytes.
#[worki_macros::command]
pub fn attach_session(
    state: State<'_, AppState>,
    id: String,
    on_data: Stream<Vec<u8>>,
) -> CmdResult<u64> {
    state
        .sessions
        .attach(&id, Box::new(move |bytes: &[u8]| on_data.send_bytes(bytes)))
        .map_err(err)
}

#[worki_macros::command]
pub fn detach_session(state: State<'_, AppState>, id: String, sink_id: u64) {
    state.sessions.detach(&id, sink_id)
}

#[worki_macros::command]
pub fn write_session(state: State<'_, AppState>, id: String, data: String) -> CmdResult<()> {
    state.sessions.write(&id, data.as_bytes()).map_err(err)
}

#[worki_macros::command]
pub fn resize_session(
    state: State<'_, AppState>,
    id: String,
    cols: u16,
    rows: u16,
) -> CmdResult<()> {
    state.sessions.resize(&id, cols, rows).map_err(err)
}

#[worki_macros::command]
pub fn dismiss_attention(state: State<'_, AppState>, id: String) -> CmdResult<()> {
    state.sessions.dismiss_attention(&id).map_err(err)
}

#[worki_macros::command]
pub fn close_session(state: State<'_, AppState>, id: String) -> CmdResult<()> {
    end_remote(state, &id);
    state.app.state::<McpLinks>().end(&id);
    state.projects.forget_session(&id).ok();
    state.sessions.close(&id).map_err(err)
}
