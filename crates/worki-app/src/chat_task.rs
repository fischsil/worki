//! A chat that does one task for worki: a job's run, a workflow step, or an expert an agent asked
//! for. It starts with its agent's settings and a first message; how it ends is its verdict.

use std::path::Path;

use worki_core::launch::ChatAgent;
use worki_core::AgentProfile;
use worki_pty::chat::ChatSetting;
use worki_pty::SessionInfo;

pub(crate) use crate::jobs::result::RESULT_INSTRUCTION;
use crate::jobs::status;
pub(crate) use crate::jobs::status::Verdict;
use crate::sessions::start_chat;
use crate::{err, AppState};

/// The settings a task's chat starts with; `None` keeps the agent's own.
#[derive(Default)]
pub(crate) struct Settings {
    pub model: Option<String>,
    pub effort: Option<String>,
    pub permission_mode: Option<String>,
    /// Only reading: the agent's read-only mode, and a task for an agent without one fails.
    pub read_only: bool,
    /// A chat to resume instead of a new one.
    pub resume: Option<String>,
}

pub(crate) struct Started {
    pub session_id: String,
    /// The settings the chat refused.
    pub warnings: Vec<String>,
}

/// The agent profile `id`, if it can run as a chat; `what` names what it would run.
pub(crate) fn chat_profile(state: &AppState, id: &str, what: &str) -> Result<AgentProfile, String> {
    let settings = state.projects.agent_settings().map_err(err)?;
    let profile = settings.profile(id).cloned().ok_or_else(|| {
        format!("There is no agent \"{id}\" in the settings anymore; pick another one")
    })?;
    ChatAgent::of(&profile).ok_or_else(|| {
        format!(
            "{} can't run as a chat, so it can't run {what}",
            profile.name
        )
    })?;
    Ok(profile)
}

/// Starts `profile`'s chat in `worktree` with `settings`, and sends it `message`.
pub(crate) async fn start(
    state: &AppState,
    project_id: &str,
    worktree: &Path,
    profile: &AgentProfile,
    settings: Settings,
    message: &str,
) -> Result<Started, String> {
    let read_only = match settings.read_only {
        true => Some(
            ChatAgent::of(profile)
                .and_then(ChatAgent::read_only_mode)
                .ok_or_else(|| {
                    format!(
                        "{} has no read-only mode worki can set, so it can't run a read-only task",
                        profile.name
                    )
                })?,
        ),
        false => None,
    };
    let info = start_chat(
        state,
        project_id.to_owned(),
        worktree.to_owned(),
        profile.id.clone(),
        settings.resume,
    )
    .await?;
    if let Some(mode) = read_only {
        let mode = ChatSetting::PermissionMode(mode.into());
        if let Err(e) = state.sessions.change_setting(&info.id, &mode) {
            state.close_sessions(|s| s.id == info.id);
            return Err(format!("The read-only mode was not set: {e}"));
        }
    }
    let warnings = [
        ("Model", settings.model.map(ChatSetting::Model)),
        ("Effort", settings.effort.map(ChatSetting::Effort)),
        (
            "Permission mode",
            settings.permission_mode.map(ChatSetting::PermissionMode),
        ),
    ]
    .into_iter()
    .filter_map(|(label, setting)| {
        let e = state.sessions.change_setting(&info.id, &setting?).err()?;
        Some(format!("{label} not set: {e}"))
    })
    .collect();
    state
        .sessions
        .send_message(&info.id, message, &[])
        .map_err(err)?;
    Ok(Started {
        session_id: info.id,
        warnings,
    })
}

/// What the task's chat says now, and its final message once it ended.
pub(crate) fn outcome(session: Option<&SessionInfo>) -> (Verdict, Option<String>) {
    let verdict = status::active(session);
    let output = (!verdict.status.is_active())
        .then(|| session?.outcome.as_ref().map(|o| o.text.trim().to_owned()))
        .flatten()
        .filter(|t| !t.is_empty());
    (verdict, output)
}
