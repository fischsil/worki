use crate::ws::Stream;
use crate::State;
use worki_core::service::ProjectService;
use worki_core::{secrets, Isolation, IsolationSettings, LogLine};
use worki_isolation::{Check, Fix, Workspace};

use crate::activity::{track, Scope};
use crate::{blocking, err, err_chain, AppState, CmdResult};

fn workspace(state: &AppState, project_id: Option<&str>) -> CmdResult<Option<Workspace>> {
    project_id
        .map(|id| {
            state
                .projects
                .project(id)
                .map(|p| ProjectService::workspace(&p, None))
                .map_err(err)
        })
        .transpose()
}

#[worki_macros::command]
pub fn isolation_settings(state: State<'_, AppState>) -> CmdResult<IsolationSettings> {
    state.projects.isolation_settings().map_err(err)
}

#[worki_macros::command(changes(IsolationSettings, WorktreeIsolation))]
pub fn save_isolation_settings(
    state: State<'_, AppState>,
    settings: IsolationSettings,
) -> CmdResult<()> {
    settings.default.validate().map_err(err)?;
    state
        .projects
        .save_isolation_settings(&settings)
        .map_err(err)
}

/// Health checks for an isolation mechanism, optionally against one project's files.
#[worki_macros::command]
pub async fn isolation_doctor(
    state: State<'_, AppState>,
    isolation: Isolation,
    project_id: Option<String>,
) -> CmdResult<Vec<Check>> {
    isolation.validate().map_err(err)?;
    let ws = workspace(state, project_id.as_deref())?;
    crate::spawn_traced(move || {
        let mut checks = isolation.backend().doctor(ws.as_ref());
        checks.extend(worki_isolation::os::checks());
        checks.extend(worki_isolation::vault::check());
        checks
    })
    .await
    .map_err(err)
}

#[worki_macros::command(changes(Doctor))]
pub async fn isolation_fix(
    state: State<'_, AppState>,
    isolation: Isolation,
    fix: Fix,
    project_id: Option<String>,
) -> CmdResult<()> {
    isolation.validate().map_err(err)?;
    // Without a project, re-confine every project using this isolation; that also removes
    // broader grants made by older versions.
    let workspaces: Vec<Workspace> = match workspace(state, project_id.as_deref())? {
        Some(ws) => vec![ws],
        None => {
            let projects = state.projects.list_projects().map_err(err)?;
            let mut out = Vec::new();
            for p in projects {
                if state.projects.isolation_for(&p).map_err(err)? == isolation {
                    out.push(ProjectService::workspace(&p, None));
                }
            }
            out
        }
    };
    blocking(move || {
        let backend = isolation.backend();
        match fix {
            Fix::Provision => backend.provision(),
            Fix::Prepare => backend.prepare(),
            Fix::GrantAccess => workspaces
                .iter()
                .try_for_each(|ws| backend.grant_access(ws)),
            Fix::BuildImage => Err(anyhow::anyhow!(
                "images are built with isolation_build_image"
            )),
        }
    })
    .await
}

/// Removes an isolated environment: stops its sessions, undoes its grants and setup, and points
/// settings that used it back to no isolation.
#[worki_macros::command(changes(IsolationSettings, Projects, Doctor, WorktreeIsolation))]
pub async fn isolation_remove(state: State<'_, AppState>, isolation: Isolation) -> CmdResult<()> {
    isolation.validate().map_err(err)?;
    if isolation == Isolation::None {
        return Ok(());
    }
    let label = isolation.label();
    state.close_sessions(|s| s.run_as.as_deref() == Some(label.as_str()));

    let projects = state.projects.list_projects().map_err(err)?;
    let workspaces: Vec<Workspace> = projects
        .iter()
        .map(|p| ProjectService::workspace(p, None))
        .collect();
    let backend_isolation = isolation.clone();
    let (removed, gone) = crate::spawn_traced(move || {
        let backend = backend_isolation.backend();
        let removed = backend.remove(&workspaces).map_err(err_chain);
        (removed, !backend.exists())
    })
    .await
    .map_err(err)?;
    // Settings move off this isolation once the account is gone, even if a later step failed.
    if let Err(e) = &removed {
        if !gone {
            return Err(e.clone());
        }
    }

    let mut settings = state.projects.isolation_settings().map_err(err)?;
    if settings.default == isolation {
        settings.default = Isolation::None;
        state
            .projects
            .save_isolation_settings(&settings)
            .map_err(err)?;
    }
    for p in projects {
        if p.isolation.resolve(&Isolation::None) == isolation {
            let patch = worki_core::ProjectPatch {
                isolation: Some(worki_core::ProjectIsolation::Inherit),
                ..Default::default()
            };
            state.projects.update_project(&p.id, patch).map_err(err)?;
        }
    }
    removed
}

#[derive(serde::Serialize)]
#[serde(rename_all = "camelCase")]
pub struct WorktreeIsolation {
    /// The worktree's own choice; `inherit` follows the project default.
    choice: worki_core::ProjectIsolation,
    /// What it runs in after resolving defaults.
    effective: Isolation,
}

#[worki_macros::command]
pub fn worktree_isolation(
    state: State<'_, AppState>,
    project_id: String,
    worktree_path: std::path::PathBuf,
) -> CmdResult<WorktreeIsolation> {
    let project = state.projects.project(&project_id).map_err(err)?;
    Ok(WorktreeIsolation {
        choice: state
            .projects
            .worktree_isolation_choice(&worktree_path)
            .map_err(err)?,
        effective: state
            .projects
            .isolation_for_worktree(&project, &worktree_path)
            .map_err(err)?,
    })
}

/// Changes a worktree's isolation: its sessions are closed and its old environment removed. The
/// terminal panel's shell runs outside the isolation and stays open.
#[worki_macros::command(changes(WorktreeIsolation, EnvironmentTemplates))]
pub async fn set_worktree_isolation(
    state: State<'_, AppState>,
    project_id: String,
    worktree_path: std::path::PathBuf,
    choice: worki_core::ProjectIsolation,
) -> CmdResult<Isolation> {
    state.close_sessions(|s| s.worktree_path == worktree_path && !s.panel);
    let scope = Scope::worktree(&worktree_path).in_project(&project_id);
    track(
        state.app.clone(),
        "Change isolation",
        scope,
        |log| async move {
            log.step("Replacing the worktree's environment…");
            state
                .projects
                .set_worktree_isolation(&project_id, &worktree_path, choice)
                .await
                .map_err(err)
        },
    )
    .await
}

/// Starts the worktree's stopped environment ahead of its first session, so starting the
/// session doesn't wait for it.
#[worki_macros::command]
pub async fn warm_worktree(
    state: State<'_, AppState>,
    project_id: String,
    worktree_path: std::path::PathBuf,
) -> CmdResult<()> {
    let project = state.projects.project(&project_id).map_err(err)?;
    let isolation = state
        .projects
        .isolation_for_worktree(&project, &worktree_path)
        .map_err(err)?;
    if !isolation.is_container() {
        return Ok(());
    }
    let ws = ProjectService::workspace(&project, Some(&worktree_path));
    let check = isolation.clone();
    if !blocking(move || Ok(check.backend().instance_stopped(&ws))).await? {
        return Ok(());
    }
    let scope = Scope::worktree(&worktree_path).in_project(&project_id);
    let title = format!("Start {}", isolation.label());
    track(state.app.clone(), title, scope, |log| async move {
        log.step("Starting the worktree's environment…");
        state
            .projects
            .agent_instance(&project, &worktree_path, &isolation)
            .await
            .map(drop)
    })
    .await
}

static BUILDING: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

/// Builds the isolation's image, streaming the build output. One build at a time.
#[worki_macros::command(changes(Doctor))]
pub async fn isolation_build_image(
    state: State<'_, AppState>,
    isolation: Isolation,
    on_log: Stream<LogLine>,
) -> CmdResult<()> {
    use std::sync::atomic::Ordering;
    isolation.validate().map_err(err)?;
    if BUILDING.swap(true, Ordering::SeqCst) {
        return Err("An image is already being built; wait for it to finish.".into());
    }
    let title = format!("Build image for {}", isolation.label());
    let result = track(state.app.clone(), title, Scope::default(), |log| {
        blocking(move || {
            isolation.backend().build_image(&mut |line| {
                log.line(LogLine::Stdout(line.clone()));
                on_log.send(LogLine::Stdout(line));
            })
        })
    })
    .await;
    BUILDING.store(false, Ordering::SeqCst);
    result
}

#[worki_macros::command]
pub async fn secret_status(scope: String, names: Vec<String>) -> CmdResult<Vec<(String, bool)>> {
    crate::spawn_traced(move || {
        names
            .into_iter()
            .map(|n| (n.clone(), secrets::is_set(&scope, &n)))
            .collect()
    })
    .await
    .map_err(err)
}

/// Stores a secret for agents in `scope` and lists it there.
#[worki_macros::command(changes(AgentSettings, SecretStatus))]
pub fn set_secret(
    state: State<'_, AppState>,
    scope: String,
    name: String,
    value: String,
) -> CmdResult<()> {
    secrets::set(&scope, &name, &value).map_err(err)?;
    state
        .projects
        .update_agent_settings(|s| s.add_secret(&scope, &name))
        .map_err(err)
}

#[worki_macros::command(changes(AgentSettings, SecretStatus))]
pub fn set_variable(
    state: State<'_, AppState>,
    scope: String,
    name: String,
    value: String,
) -> CmdResult<()> {
    if !secrets::is_managed_scope(&scope) {
        return Err(err(format!("Variables can't be set in scope {scope}")));
    }
    let settings = state.projects.agent_settings().map_err(err)?;
    if settings.secret_names(&scope).contains(&name) {
        secrets::delete(&scope, &name).map_err(err)?;
    }
    state
        .projects
        .update_agent_settings(|s| s.set_variable(&scope, &name, &value))
        .map_err(err)
}

#[worki_macros::command(changes(AgentSettings))]
pub fn delete_variable(state: State<'_, AppState>, scope: String, name: String) -> CmdResult<()> {
    state
        .projects
        .update_agent_settings(|s| s.remove_variable(&scope, &name))
        .map_err(err)
}

#[worki_macros::command(changes(AgentSettings, SecretStatus, AgentStatuses))]
pub fn delete_secret(state: State<'_, AppState>, scope: String, name: String) -> CmdResult<()> {
    secrets::delete(&scope, &name).map_err(err)?;
    state
        .projects
        .update_agent_settings(|s| s.remove_secret(&scope, &name))
        .map_err(err)
}
