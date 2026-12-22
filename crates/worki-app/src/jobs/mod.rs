use std::collections::{HashMap, HashSet};
use std::path::PathBuf;
use std::sync::Mutex;
use std::time::{Duration, Instant};

use crate::{App, State};
use worki_core::jobs::{self, Due, Job, JobOverview, JobRun, JobSpec, Place, RunStatus, Schedule};
use worki_core::launch::ChatAgent;
use worki_core::{CreateWorktree, Project, ProjectKind};
use worki_pty::chat::ChatSetting;
use worki_pty::{Activity, SessionInfo, SessionState};

use crate::commands::create_worktree_tracked;
use crate::rpc::{self, Data};
use crate::sessions::{discard_conversations, start_chat};
use crate::{err, AppState, CmdResult};

pub(crate) mod result;
pub(crate) mod status;

use result::RESULT_INSTRUCTION;

const TICK: Duration = Duration::from_secs(10);
const NEVER_STARTED: &str = "worki stopped before the run started";
/// How long a failed run's chat stays open; "Open session" resumes it later.
const KEEP_CHAT: Duration = Duration::from_secs(60 * 60);

#[derive(Default)]
pub struct JobRuns {
    /// Runs whose session is still being started.
    starting: Mutex<HashSet<String>>,
    /// Chats of finished runs, by session id.
    ended: Mutex<HashMap<String, Ended>>,
    /// The turns of each chat, by session id, whose outcome is already in its run.
    handled: Mutex<HashMap<String, Handled>>,
}

struct Handled {
    created_at: u64,
    turns: u32,
}

struct Ended {
    at: Instant,
    keep: Duration,
    created_at: u64,
    turns: u32,
}

fn busy(s: &SessionInfo) -> bool {
    s.state == SessionState::Running && s.activity != Activity::Idle
}

fn lock<T>(m: &Mutex<T>) -> std::sync::MutexGuard<'_, T> {
    m.lock().unwrap_or_else(|e| e.into_inner())
}

enum RunError {
    Skip(String),
    Fail(String),
}

impl From<String> for RunError {
    fn from(e: String) -> Self {
        Self::Fail(e)
    }
}

impl From<&str> for RunError {
    fn from(e: &str) -> Self {
        Self::Fail(e.into())
    }
}

pub fn start_scheduler(app: App) {
    crate::runtime::spawn(async move {
        interrupt_runs(&app);
        crate::workflows::run::interrupt(app.state::<AppState>());
        loop {
            tick(&app).await;
            tokio::time::sleep(TICK).await;
        }
    });
}

async fn tick(app: &App) {
    let state = app.state::<AppState>();
    let sessions = state.sessions.list();
    let mut changed = refresh_runs(app, state, &sessions);
    changed |= refresh_continued_runs(app, state, &sessions);
    close_ended_chats(app, state, &sessions);
    if crate::workflows::run::refresh(app, state, &sessions) {
        rpc::changed(app, &[Data::WorkflowRuns]);
    }
    match state.projects.take_due_jobs(jobs::now()) {
        Ok(due) => {
            for (job, due) in due {
                changed = true;
                let result = match due {
                    Due::Missed => state
                        .projects
                        .add_job_run(
                            &job.id,
                            RunStatus::Skipped,
                            Some("worki was closed at run time".into()),
                        )
                        .map(drop)
                        .map_err(err),
                    Due::Run => launch(app, state, job).map(drop),
                };
                if let Err(e) = result {
                    tracing::warn!("starting a job run: {e}");
                }
            }
        }
        Err(e) => tracing::warn!("reading due jobs: {e:#}"),
    }
    if changed {
        rpc::changed(app, &[Data::Jobs]);
    }
}

/// Runs still active from the last time worki ran lost their session when it quit. Each keeps
/// its session id, so "Open session" can resume the chat.
fn interrupt_runs(app: &App) {
    let state = app.state::<AppState>();
    for run in state.projects.active_job_runs().unwrap_or_default() {
        let message = match run.session_id {
            Some(_) => "worki was closed during the run",
            None => NEVER_STARTED,
        };
        finish(state, run, RunStatus::Failed, Some(message.into()));
    }
}

/// Moves active runs on from what their sessions do now.
fn refresh_runs(app: &App, state: &AppState, sessions: &[SessionInfo]) -> bool {
    let runs = app.state::<JobRuns>();
    let active = match state.projects.active_job_runs() {
        Ok(active) => active,
        Err(e) => {
            tracing::warn!("reading active job runs: {e:#}");
            return false;
        }
    };
    if active.is_empty() {
        return false;
    }
    let mut changed = false;
    for run in active {
        let Some(session_id) = run.session_id.clone() else {
            if !lock(&runs.starting).contains(&run.id) {
                finish(state, run, RunStatus::Failed, Some(NEVER_STARTED.into()));
                changed = true;
            }
            continue;
        };
        let session = sessions.iter().find(|s| s.id == session_id);
        let verdict = status::active(session);
        let status = verdict.status;
        let message = verdict.message.clone().or_else(|| run.message.clone());
        if status.is_active() {
            if status != run.status || message != run.message {
                changed = true;
                save(
                    state,
                    JobRun {
                        status,
                        message,
                        ..run
                    },
                );
            }
        } else {
            if let Some(s) = session {
                handled(runs, s);
                let keep = match status {
                    RunStatus::Done => Duration::ZERO,
                    _ => KEEP_CHAT,
                };
                lock(&runs.ended).insert(
                    s.id.clone(),
                    Ended {
                        at: Instant::now(),
                        keep,
                        created_at: s.created_at,
                        turns: s.turns_ended,
                    },
                );
            }
            finish(
                state,
                JobRun {
                    seen: verdict.seen(run.seen),
                    ..run
                },
                status,
                message,
            );
            changed = true;
        }
    }
    changed
}

fn handled(runs: &JobRuns, s: &SessionInfo) {
    lock(&runs.handled).insert(
        s.id.clone(),
        Handled {
            created_at: s.created_at,
            turns: s.turns_ended,
        },
    );
}

/// Moves finished runs on from the turns of chats the user went on with: a new result, or a
/// failure again, which then needs the user again.
fn refresh_continued_runs(app: &App, state: &AppState, sessions: &[SessionInfo]) -> bool {
    let runs = app.state::<JobRuns>();
    lock(&runs.handled).retain(|id, _| sessions.iter().any(|s| &s.id == id));
    let mut changed = false;
    for s in sessions {
        let Some(outcome) = &s.outcome else { continue };
        if s.state != SessionState::Running || s.activity != Activity::Idle {
            continue;
        }
        let known = lock(&runs.handled)
            .get(&s.id)
            .filter(|h| h.created_at == s.created_at)
            .map(|h| h.turns);
        if known.is_some_and(|turns| turns >= s.turns_ended) {
            continue;
        }
        handled(runs, s);
        let run = match state.projects.job_run_by_session(&s.id) {
            Ok(Some(run)) if !run.status.is_active() => run,
            Ok(_) => continue,
            Err(e) => {
                tracing::warn!("reading the job run of session {}: {e:#}", s.id);
                continue;
            }
        };
        let Some(verdict) = status::continued(&run, outcome) else {
            continue;
        };
        // A chat worki reattached to replays its turns; the same outcome again isn't news.
        let same = verdict.status == run.status && verdict.message == run.message;
        if known.is_none() && s.resumable && same {
            continue;
        }
        save(
            state,
            JobRun {
                seen: verdict.seen(run.seen),
                status: verdict.status,
                message: verdict.message,
                ..run
            },
        );
        changed = true;
    }
    changed
}

/// Closes a finished run's chat once it has sat idle for its `keep` time. A chat the user went on
/// with after the run is theirs and stays.
fn close_ended_chats(app: &App, state: &AppState, sessions: &[SessionInfo]) {
    let runs = app.state::<JobRuns>();
    let mut ended = lock(&runs.ended);
    if ended.is_empty() {
        return;
    }
    let mut closing = HashSet::new();
    ended.retain(|id, ended| {
        let Some(s) = sessions.iter().find(|s| &s.id == id) else {
            return false;
        };
        if s.created_at != ended.created_at || s.turns_ended > ended.turns {
            return false;
        }
        if busy(s) || ended.at.elapsed() < ended.keep {
            return true;
        }
        closing.insert(id.clone());
        false
    });
    drop(ended);
    state.close_sessions(|s| closing.contains(&s.id));
}

/// Ends a run. Its chat is no longer reopened when worki starts again.
fn finish(state: &AppState, run: JobRun, status: RunStatus, message: Option<String>) {
    if let Some(id) = &run.session_id {
        if let Err(e) = state.projects.forget_session(id) {
            tracing::warn!("forgetting the session of job run {}: {e:#}", run.id);
        }
    }
    save(
        state,
        JobRun {
            status,
            message,
            ..run
        },
    );
}

fn save(state: &AppState, run: JobRun) {
    if let Err(e) = state.projects.update_job_run(run) {
        tracing::warn!("saving a job run: {e:#}");
    }
}

fn launch(app: &App, state: &AppState, job: Job) -> CmdResult<JobRun> {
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
        let result = run_job(state, &job).await;
        let run = match result {
            Ok((session_id, path, warnings)) => JobRun {
                session_id: Some(session_id),
                worktree_path: Some(path),
                message: (!warnings.is_empty()).then(|| warnings.join("; ")),
                ..started
            },
            Err(RunError::Skip(message)) => JobRun {
                status: RunStatus::Skipped,
                message: Some(message),
                ..started
            },
            Err(RunError::Fail(message)) => JobRun {
                status: RunStatus::Failed,
                message: Some(message),
                ..started
            },
        };
        save(state, run.clone());
        lock(&app.state::<JobRuns>().starting).remove(&run.id);
        rpc::changed(&app, &[Data::Jobs]);
    });
    Ok(run)
}

/// Starts the job's agent as a chat in its workspace, or resumes the last run's, and sends it
/// the prompt.
async fn run_job(state: &AppState, job: &Job) -> Result<(String, PathBuf, Vec<String>), RunError> {
    let projects = &state.projects;
    let project = projects.project(&job.project_id).map_err(err)?;
    let settings = projects.agent_settings().map_err(err)?;
    let profile = settings
        .profile(&job.spec.profile_id)
        .cloned()
        .ok_or("The job's agent was removed; pick another one")?;
    ChatAgent::of(&profile)
        .ok_or_else(|| format!("{} can't run as a chat, so it can't run jobs", profile.name))?;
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
    [
        ("Model", spec.model.clone().map(ChatSetting::Model)),
        ("Effort", spec.effort.clone().map(ChatSetting::Effort)),
        (
            "Permission mode",
            spec.permission_mode
                .clone()
                .map(ChatSetting::PermissionMode),
        ),
    ]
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

#[worki_macros::command]
pub fn list_jobs(state: State<'_, AppState>) -> CmdResult<Vec<JobOverview>> {
    state.projects.job_overview().map_err(err)
}

#[worki_macros::command]
pub fn job_runs(state: State<'_, AppState>, job_id: String) -> CmdResult<Vec<JobRun>> {
    state.projects.job_runs(&job_id).map_err(err)
}

#[worki_macros::command(changes(Jobs))]
pub fn save_job(
    state: State<'_, AppState>,
    id: Option<String>,
    project_id: String,
    spec: JobSpec,
    enabled: bool,
) -> CmdResult<Job> {
    state
        .projects
        .save_job(id.as_deref(), &project_id, spec, enabled)
        .map_err(err)
}

#[worki_macros::command(changes(Jobs))]
pub async fn delete_job(state: State<'_, AppState>, id: String) -> CmdResult<()> {
    let conversations = state.projects.delete_job(&id).map_err(err)?;
    discard_conversations(state, conversations).await;
    Ok(())
}

#[worki_macros::command(changes(Jobs))]
pub fn set_job_enabled(state: State<'_, AppState>, id: String, enabled: bool) -> CmdResult<Job> {
    state.projects.set_job_enabled(&id, enabled).map_err(err)
}

#[worki_macros::command(changes(Jobs))]
pub fn run_job_now(state: State<'_, AppState>, id: String) -> CmdResult<JobRun> {
    let job = state.projects.job(&id).map_err(err)?;
    launch(&state.app, state, job)
}

#[worki_macros::command]
pub fn next_job_run(schedule: Schedule) -> Option<i64> {
    jobs::next_run(&schedule, jobs::now())
}

#[worki_macros::command(changes(Jobs))]
pub fn dismiss_job_run(state: State<'_, AppState>, id: String) -> CmdResult<()> {
    state.projects.dismiss_job_run(&id).map_err(err)
}
