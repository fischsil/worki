//! Starts a job's run: its agent with the prompt, or its workflow, in the job's workspace.

use std::path::PathBuf;

use worki_core::jobs::{self, Job, JobRun, JobSpec, Place, RunStatus};
use worki_core::launch::ChatAgent;
use worki_core::{AgentProfile, CreateWorktree, Project, ProjectKind};
use worki_pty::chat::ChatSetting;
use worki_pty::SessionState;

use super::result::RESULT_INSTRUCTION;
use super::{busy, lock, save, JobRuns, RunError};
use crate::commands::create_worktree_tracked;
use crate::rpc::{self, Data};
use crate::sessions::start_chat;
use crate::{err, App, AppState, CmdResult};

pub(super) fn launch(app: &App, state: &AppState, job: Job) -> CmdResult<JobRun> {
    let projects = &state.projects;
    let active = projects.active_job_runs().map_err(err)?;
    if active.iter().any(|r| r.job_id == job.id) {
        return projects
            .add_job_run(
                &job.id,
                RunStatus::Skipped,
                Some("The previous run is still active".into()),
            )
            .map_err(err);
    }
    let run = projects
        .add_job_run(&job.id, RunStatus::Running, None)
        .map_err(err)?;
    lock(&app.state::<JobRuns>().starting).insert(run.id.clone());
    let app = app.clone();
    let started = run.clone();
    crate::runtime::spawn(async move {
        let state = app.state::<AppState>();
        if job.spec.workflow.is_some() {
            let result = run_workflow_job(&app, state, &job, &started.id).await;
            if let Err(e) = result {
                save(state, failed_start(started.clone(), e));
            }
            lock(&app.state::<JobRuns>().starting).remove(&started.id);
            rpc::changed(&app, &[Data::Jobs, Data::WorkflowRuns]);
            return;
        }
        let result = run_job(state, &job).await;
        let run = match result {
            Ok((session_id, path, warnings)) => JobRun {
                session_id: Some(session_id),
                worktree_path: Some(path),
                message: (!warnings.is_empty()).then(|| warnings.join("; ")),
                ..started
            },
            Err(e) => failed_start(started, e),
        };
        save(state, run.clone());
        lock(&app.state::<JobRuns>().starting).remove(&run.id);
        rpc::changed(&app, &[Data::Jobs]);
    });
    Ok(run)
}

fn failed_start(run: JobRun, e: RunError) -> JobRun {
    let (status, message) = match e {
        RunError::Skip(message) => (RunStatus::Skipped, message),
        RunError::Fail(message) => (RunStatus::Failed, message),
    };
    JobRun {
        status,
        message: Some(message),
        ..run
    }
}

async fn run_workflow_job(
    app: &App,
    state: &AppState,
    job: &Job,
    run_id: &str,
) -> Result<(), RunError> {
    let id = job.spec.workflow.as_deref().unwrap_or_default();
    let workflow = state.projects.workflow(id).map_err(err)?;
    state.projects.check_workflow(&workflow.spec).map_err(err)?;
    let project = state.projects.project(&job.project_id).map_err(err)?;
    let path = workspace(state, job, &project).await?;
    crate::workflows::run::start(app, state, &project.id, &path, &workflow, "", Some(run_id))?;
    Ok(())
}

/// Starts the job's agent as a chat in its workspace, or resumes the last run's, and sends it
/// the prompt.
async fn run_job(state: &AppState, job: &Job) -> Result<(String, PathBuf, Vec<String>), RunError> {
    let projects = &state.projects;
    let project = projects.project(&job.project_id).map_err(err)?;
    let profile = chat_profile(state, &job.spec.profile_id, "jobs")?;
    let previous = close_previous_chat(state, job)?;
    let path = workspace(state, job, &project).await?;
    let resume = previous
        .filter(|run| job.spec.reuse_session && run.worktree_path.as_ref() == Some(&path))
        .and_then(|run| run.session_id);
    let info = start_chat(
        state,
        project.id.clone(),
        path.clone(),
        profile.id.clone(),
        resume,
    )
    .await?;
    let warnings = apply_settings(state, &info.id, &job.spec);
    state
        .sessions
        .send_message(
            &info.id,
            &format!("{}\n\n{RESULT_INSTRUCTION}", job.spec.prompt.trim_end()),
            &[],
        )
        .map_err(err)?;
    Ok((info.id, path, warnings))
}

/// One idle chat per job is enough: a new run closes the last one's, which "Open session" can
/// resume. A chat that works or waits is the user's now, and stays. A reused chat is closed and
/// resumed too, so the run's status can't come from the last run's turns.
fn close_previous_chat(state: &AppState, job: &Job) -> Result<Option<JobRun>, RunError> {
    let Some(run) = state.projects.last_session_run(&job.id).map_err(err)? else {
        return Ok(None);
    };
    let id = run.session_id.as_deref();
    let in_use = state
        .sessions
        .list()
        .iter()
        .any(|s| Some(s.id.as_str()) == id && busy(s));
    if !in_use {
        state.close_sessions(|s| Some(s.id.as_str()) == id);
    } else if job.spec.reuse_session {
        return Err(RunError::Skip(
            "The last run's session is still busy".into(),
        ));
    }
    Ok(Some(run))
}

fn apply_settings(state: &AppState, session: &str, spec: &JobSpec) -> Vec<String> {
    apply_chat_settings(
        state,
        session,
        [
            ("Model", spec.model.clone().map(ChatSetting::Model)),
            ("Effort", spec.effort.clone().map(ChatSetting::Effort)),
            (
                "Permission mode",
                spec.permission_mode
                    .clone()
                    .map(ChatSetting::PermissionMode),
            ),
        ],
    )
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

/// Applies each setting given; one the chat refuses becomes a warning.
pub(crate) fn apply_chat_settings(
    state: &AppState,
    session: &str,
    settings: impl IntoIterator<Item = (&'static str, Option<ChatSetting>)>,
) -> Vec<String> {
    settings
        .into_iter()
        .filter_map(|(label, setting)| {
            let e = state.sessions.change_setting(session, &setting?).err()?;
            Some(format!("{label} not set: {e}"))
        })
        .collect()
}

async fn workspace(state: &AppState, job: &Job, project: &Project) -> Result<PathBuf, RunError> {
    if project.kind == ProjectKind::Folder {
        return Ok(project.repo_path.clone());
    }
    let projects = &state.projects;
    let worktrees = projects.list_worktrees(&project.id).await.map_err(err)?;
    match &job.spec.place {
        Place::Main => {
            let main = worktrees
                .iter()
                .find(|w| w.is_main)
                .map(|w| w.path.clone())
                .ok_or("The project has no main checkout")?;
            let busy =
                state.sessions.list().iter().any(|s| {
                    s.worktree_path == main && !s.panel && s.state == SessionState::Running
                });
            if busy {
                return Err(RunError::Skip(
                    "Another session is open in the main checkout".into(),
                ));
            }
            Ok(main)
        }
        Place::Same => {
            if let Some(path) = &job.worktree_path {
                if worktrees.iter().any(|w| &w.path == path) {
                    return Ok(path.clone());
                }
            }
            let name = format!("{}worktree", jobs::branch_prefix(job));
            let path = create_worktree(state, project, job, name, None).await?;
            projects
                .set_job_worktree(&job.id, path.clone())
                .map_err(err)?;
            Ok(path)
        }
        Place::Fresh { base } => {
            let name = format!("{}{}", jobs::branch_prefix(job), jobs::run_stamp());
            create_worktree(state, project, job, name, base.clone()).await
        }
    }
}

async fn create_worktree(
    state: &AppState,
    project: &Project,
    job: &Job,
    name: String,
    base: Option<String>,
) -> Result<PathBuf, RunError> {
    let req = CreateWorktree {
        name,
        base: base
            .filter(|b| !b.trim().is_empty())
            .unwrap_or_else(|| project.default_base.clone()),
        run_setup: true,
        isolation: job.spec.isolation.clone(),
    };
    let created = create_worktree_tracked(state, project.id.clone(), req).await?;
    Ok(created.worktree.path)
}
