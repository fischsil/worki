use std::collections::HashSet;
use std::path::{Path, PathBuf};

use crate::State;
use worki_core::service::{CreatedWorktree, ProjectFiles, SetupScripts};
use worki_core::*;
use worki_isolation::ssh;

use crate::activity::{track, Scope};
use crate::sessions::discard_conversations;
use crate::{blocking, err, err_chain, AppState, CmdResult};

mod branches;
mod worktrees;

pub use branches::*;
pub use worktrees::*;

#[worki_macros::command]
pub fn list_projects(state: State<'_, AppState>) -> CmdResult<Vec<Project>> {
    state.projects.list_projects().map_err(err)
}

#[worki_macros::command(changes(Projects))]
pub async fn add_project(state: State<'_, AppState>, path: PathBuf) -> CmdResult<Project> {
    track(
        state.app.clone(),
        "Add project",
        Scope::default(),
        |log| async move {
            log.step(format!("Reading {}…", path.display()));
            state.projects.add_project(&path).await.map_err(err)
        },
    )
    .await
}

#[worki_macros::command(changes(Projects))]
pub async fn create_project(state: State<'_, AppState>, name: String) -> CmdResult<Project> {
    track(
        state.app.clone(),
        "Create project",
        Scope::default(),
        |log| async move {
            log.step(format!("Creating {}…", name.trim()));
            state.projects.create_project(&name).await.map_err(err)
        },
    )
    .await
}

/// What deleting the project's files would move to the Trash; `None` when it isn't
/// in worki's folder.
#[worki_macros::command]
pub async fn project_files(
    state: State<'_, AppState>,
    id: String,
) -> CmdResult<Option<ProjectFiles>> {
    state.projects.project_files(&id).await.map_err(err)
}

/// `password`, when given, is stored in the Keychain vault before connecting.
#[worki_macros::command(changes(Projects, SshPassword))]
pub async fn add_remote_project(
    state: State<'_, AppState>,
    remote: Remote,
    path: PathBuf,
    password: Option<String>,
) -> CmdResult<Project> {
    let remote = match &remote.host_id {
        Some(id) => {
            let mut r = remote.clone();
            state.projects.ssh_host(id).map_err(err)?.apply(&mut r);
            r
        }
        None => remote,
    };
    remote.target().validate().map_err(err_chain)?;
    if let Some(password) = password.as_deref().filter(|p| !p.is_empty()) {
        ssh::set_password(&remote.target(), Some(password)).map_err(err_chain)?;
    }
    track(
        state.app.clone(),
        "Add remote project",
        Scope::default(),
        |log| async move {
            log.step(format!("Connecting to {}…", remote.host));
            state
                .projects
                .add_remote_project(remote, &path)
                .await
                .map_err(err)
        },
    )
    .await
}

/// Keeps a remote project's stored password when its host, user or port change.
#[worki_macros::command(changes(Projects, SetupScripts, SshPassword))]
pub fn update_project(
    state: State<'_, AppState>,
    id: String,
    patch: ProjectPatch,
) -> CmdResult<Project> {
    let before = state
        .projects
        .project(&id)
        .map_err(err)?
        .remote
        .map(|r| r.target());
    let project = state.projects.update_project(&id, patch).map_err(err)?;
    let after = project.remote.as_ref().map(|r| r.target());
    if let (Some(old), Some(new)) = (before, after) {
        if old != new && ssh::has_password(&old) && !ssh::has_password(&new) {
            let password = ssh::password(&old);
            ssh::set_password(&new, password.as_deref()).map_err(err_chain)?;
            ssh::set_password(&old, None).map_err(err_chain)?;
        }
    }
    Ok(project)
}

#[worki_macros::command]
pub fn ssh_hosts(state: State<'_, AppState>) -> CmdResult<Vec<SshHost>> {
    state.projects.ssh_hosts().map_err(err)
}

/// Saves a host profile; its stored password moves along when host, user or port change, and
/// `password`, when given, replaces it.
#[worki_macros::command(changes(SshHosts, SshPassword, Projects))]
pub fn save_ssh_host(
    state: State<'_, AppState>,
    host: SshHost,
    password: Option<String>,
) -> CmdResult<SshHost> {
    let before = (!host.id.is_empty())
        .then(|| state.projects.ssh_host(&host.id).ok())
        .flatten()
        .map(|h| h.target());
    let saved = state.projects.save_ssh_host(host).map_err(err)?;
    let after = saved.target();
    if let Some(old) = before.filter(|old| *old != after) {
        if ssh::has_password(&old) && !ssh::has_password(&after) {
            let moved = ssh::password(&old);
            ssh::set_password(&after, moved.as_deref()).map_err(err_chain)?;
            ssh::set_password(&old, None).map_err(err_chain)?;
        }
    }
    if let Some(password) = password.as_deref().filter(|p| !p.is_empty()) {
        ssh::set_password(&after, Some(password)).map_err(err_chain)?;
    }
    Ok(saved)
}

#[worki_macros::command(changes(SshHosts, Projects))]
pub fn delete_ssh_host(state: State<'_, AppState>, id: String) -> CmdResult<()> {
    state.projects.delete_ssh_host(&id).map_err(err)
}

#[worki_macros::command]
pub fn ssh_password_set(host: String, user: Option<String>, port: Option<u16>) -> bool {
    ssh::has_password(&ssh::SshTarget::new(host, user, port))
}

/// Stores the login password for `remote`, or removes it with `None`.
#[worki_macros::command(changes(SshPassword))]
pub fn set_ssh_password(
    host: String,
    user: Option<String>,
    port: Option<u16>,
    password: Option<String>,
) -> CmdResult<()> {
    let target = ssh::SshTarget::new(host, user, port);
    target.validate().map_err(err_chain)?;
    ssh::set_password(&target, password.as_deref()).map_err(err_chain)
}

#[worki_macros::command(changes(Projects, Jobs))]
pub async fn remove_project(
    state: State<'_, AppState>,
    id: String,
    delete_files: bool,
) -> CmdResult<Option<String>> {
    let project = state.projects.project(&id).map_err(err)?;
    state.close_sessions(|s| project.contains(&s.worktree_path));
    let title = format!("Remove project {}", project.name);
    track(
        state.app.clone(),
        title,
        Scope::default(),
        |log| async move {
            log.step("Removing the worktrees' environments…");
            if delete_files {
                state.projects.delete_project(&id).await.map_err(err)
            } else {
                state.projects.remove_project(&id).await.map_err(err)
            }
        },
    )
    .await
}

#[worki_macros::command(changes(Projects))]
pub fn reorder_projects(state: State<'_, AppState>, ids: Vec<String>) -> CmdResult<()> {
    state.projects.reorder_projects(&ids).map_err(err)
}

#[worki_macros::command]
pub fn agent_settings(state: State<'_, AppState>) -> CmdResult<AgentSettings> {
    state.projects.agent_settings().map_err(err)
}

/// Saves what the agents dialog edits; secrets and what new environments get set up with stay.
#[worki_macros::command(changes(AgentSettings, AgentStatuses))]
pub fn save_agent_profiles(
    state: State<'_, AppState>,
    profiles: Vec<AgentProfile>,
    default_profile: Option<String>,
) -> CmdResult<()> {
    state
        .projects
        .update_agent_settings(|s| {
            s.profiles = profiles;
            s.default_profile = default_profile;
        })
        .map_err(err)
}

/// Starts new sessions of the agent run by `agent` (its executable) with Remote Control, or
/// without.
#[worki_macros::command(changes(AgentSettings))]
pub fn set_remote_control(
    state: State<'_, AppState>,
    agent: String,
    enabled: bool,
) -> CmdResult<()> {
    let mut known = true;
    state
        .projects
        .update_agent_settings(|s| match s.remote_control_mut(&agent) {
            Some(setting) => *setting = enabled,
            None => known = false,
        })
        .map_err(err)?;
    if known {
        Ok(())
    } else {
        Err(format!("{agent} has no Remote Control setting"))
    }
}

/// The Claude Code settings passed to sessions in isolated environments.
#[worki_macros::command(changes(AgentSettings))]
pub fn set_claude_settings(state: State<'_, AppState>, settings: JsonObject) -> CmdResult<()> {
    state
        .projects
        .update_agent_settings(|s| s.claude_settings = settings)
        .map_err(err)
}

/// What isolated Claude sessions get until the user changes it.
#[worki_macros::command]
pub fn default_claude_settings() -> JsonObject {
    worki_core::default_claude_settings()
}

/// The human's own Claude Code settings, to start isolated sessions' settings from.
#[worki_macros::command]
pub async fn host_claude_settings() -> CmdResult<JsonObject> {
    blocking(worki_core::agents::host_claude_settings).await
}

/// Puts text on the clipboard natively, for writes that don't come from a click or key press
/// (the web clipboard refuses those), such as a terminal program copying through OSC 52.
#[worki_macros::command]
pub async fn write_clipboard(text: String) -> CmdResult<()> {
    crate::spawn_traced(move || crate::pipe_into("/usr/bin/pbcopy", text.as_bytes()))
        .await
        .map_err(err)?
        .map_err(err)
}

/// Writes a file the user picked a location for in the save dialog, such as a chat diagram.
#[worki_macros::command]
pub async fn save_file(path: PathBuf, contents: Vec<u8>) -> CmdResult<()> {
    crate::spawn_traced(move || std::fs::write(&path, contents))
        .await
        .map_err(err)?
        .map_err(err)
}
