use std::collections::{HashMap, HashSet};
use std::sync::Mutex;
use std::time::{Duration, Instant};

use crate::{App, State};
use worki_core::jobs::{self, Due, Job, JobOverview, JobRun, JobSpec, RunStatus, Schedule};
use worki_pty::{Activity, SessionInfo, SessionState};

use crate::rpc::{self, Data};
use crate::sessions::discard_conversations;
use crate::{err, AppState, CmdResult};

mod launch;
pub(crate) mod result;
pub(crate) mod status;

use launch::launch;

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
        if runs_a_workflow(state, &run) {
            continue;
        }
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
        if runs_a_workflow(state, &run) {
            continue;
        }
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

/// The workflow run moves such a job run on (ADR 0024).
fn runs_a_workflow(state: &AppState, run: &JobRun) -> bool {
    matches!(state.projects.workflow_run_of_job_run(&run.id), Ok(Some(_)))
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

#[worki_macros::command]
pub fn list_jobs(state: State<'_, AppState>) -> CmdResult<Vec<JobOverview>> {
    state.projects.job_overview().map_err(err)
}

#[worki_macros::command]
pub fn job_runs(state: State<'_, AppState>, job_id: String) -> CmdResult<Vec<JobRun>> {
    state.projects.job_runs(&job_id).map_err(err)
}

#[worki_macros::command(changes(Jobs))]
pub async fn save_job(
    state: State<'_, AppState>,
    group_id: Option<String>,
    project_ids: Vec<String>,
    spec: JobSpec,
    enabled: bool,
) -> CmdResult<Vec<Job>> {
    let (jobs, removed) = state
        .projects
        .save_job_group(group_id.as_deref(), &project_ids, spec, enabled)
        .map_err(err)?;
    discard_conversations(state, removed).await;
    Ok(jobs)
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
