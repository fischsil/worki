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

mod accounts;
mod attachments;
mod chat;
mod options;
mod prepare;
mod restore;

pub use accounts::*;
pub use attachments::*;
pub use chat::*;
pub use options::*;
pub use prepare::*;
pub use restore::*;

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

#[worki_macros::command(changes(Sessions))]
pub fn close_session(state: State<'_, AppState>, id: String) -> CmdResult<()> {
    end_remote(state, &id);
    state.app.state::<McpLinks>().end(&id);
    state.projects.forget_session(&id).ok();
    state.sessions.close(&id).map_err(err)
}
