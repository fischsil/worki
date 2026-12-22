//! Moves workflow runs on: each step is a chat started through `start_chat` (one per branch of a
//! parallel step), and the next step starts when they all ended (ADR 0024).

use std::collections::HashSet;
use std::path::Path;
use std::sync::Mutex;

use worki_core::definitions::{Permission, Step};
use worki_core::jobs::RunStatus;
use worki_core::launch::ChatAgent;
use worki_core::workflow_runs::{self, Next, StepRun, WorkflowRun};
use worki_pty::chat::ChatSetting;
use worki_pty::SessionInfo;

use crate::jobs::launch::{apply_chat_settings, chat_profile};
use crate::jobs::result::RESULT_INSTRUCTION;
use crate::jobs::status::{self, Verdict};
use crate::rpc::{self, Data};
use crate::sessions::start_chat;
use crate::{err, App, AppState, CmdResult};

const NEVER_STARTED: &str = "worki stopped before the step started";
const CLOSED: &str = "worki was closed during the step";
/// The permission mode that only reads, for agents that offer it.
const READ_ONLY_MODE: &str = "plan";

/// Runs whose current step's chat is being started.
#[derive(Default)]
pub struct Starting(Mutex<HashSet<String>>);

fn starting(app: &App) -> std::sync::MutexGuard<'_, HashSet<String>> {
    crate::jobs::lock(&app.state::<Starting>().0)
}

fn save(state: &AppState, run: WorkflowRun) -> WorkflowRun {
    match state.projects.update_workflow_run(run.clone()) {
        Ok(run) => run,
        Err(e) => {
            tracing::warn!("saving workflow run {}: {e:#}", run.id);
            run
        }
    }
}

pub fn start(
    app: &App,
    state: &AppState,
    project_id: &str,
    worktree: &Path,
    workflow_id: &str,
    input: &str,
    job_run_id: Option<&str>,
) -> CmdResult<WorkflowRun> {
    let workflow = state.projects.workflow(workflow_id).map_err(err)?;
    let run = state
        .projects
        .start_workflow_run(project_id, worktree, &workflow, input, job_run_id)
        .map_err(err)?;
    Ok(advance(app, state, run))
}

fn waits_for_me(run: &WorkflowRun) -> bool {
    run.current()
        .first()
        .is_some_and(|s| matches!(run.plan.steps[s.step], Step::WaitForMe))
}

/// Runs still active from the last time worki ran lost their steps' chats when it quit.
pub fn interrupt(state: &AppState) {
    for mut run in state.projects.active_workflow_runs().unwrap_or_default() {
        if waits_for_me(&run) {
            continue;
        }
        for step in run.current_mut() {
            if step.status.is_active() {
                step.status = RunStatus::Failed;
                let why = if step.session_id.is_some() {
                    CLOSED
                } else {
                    NEVER_STARTED
                };
                step.message = Some(why.into());
            }
        }
        run.status = RunStatus::Failed;
        run.message = Some(CLOSED.into());
        save(state, run);
    }
}

/// Moves every active run on from what its steps' chats do now. Returns whether anything changed.
pub fn refresh(app: &App, state: &AppState, sessions: &[SessionInfo]) -> bool {
    let active = match state.projects.active_workflow_runs() {
        Ok(active) => active,
        Err(e) => {
            tracing::warn!("reading active workflow runs: {e:#}");
            return false;
        }
    };
    let mut changed = false;
    for mut run in active {
        if starting(app).contains(&run.id) || waits_for_me(&run) {
            continue;
        }
        if run.current().is_empty() {
            advance(app, state, run);
            changed = true;
            continue;
        }
        let mut moved = false;
        let ended: Vec<Verdict> = run
            .current_mut()
            .iter_mut()
            .filter(|s| s.status.is_active())
            .filter_map(|step| {
                let was = (step.status, step.message.clone());
                let ended = follow(state, step, sessions);
                moved |= was != (step.status, step.message.clone());
                ended
            })
            .collect();
        run.seen = ended.iter().fold(run.seen, |seen, v| v.seen(seen));
        if run.current().iter().all(|s| !s.status.is_active()) {
            advance(app, state, run);
            changed = true;
        } else if show_active(&mut run) || moved {
            save(state, run);
            changed = true;
        }
    }
    changed
}

/// Takes what a step's chat does now into the step; ends it when the chat did, and returns why.
fn follow(state: &AppState, step: &mut StepRun, sessions: &[SessionInfo]) -> Option<Verdict> {
    let Some(session_id) = step.session_id.clone() else {
        end_step(state, step, RunStatus::Failed, Some(NEVER_STARTED.into()));
        return None;
    };
    let session = sessions.iter().find(|s| s.id == session_id);
    let verdict = status::active(session);
    if verdict.status.is_active() {
        step.status = verdict.status;
        step.message = verdict.message;
        return None;
    }
    step.output = session
        .and_then(|s| s.outcome.as_ref())
        .map(|o| o.text.clone());
    end_step(state, step, verdict.status, verdict.message.clone());
    if verdict.status == RunStatus::Done {
        state.close_sessions(|s| s.id == session_id);
    }
    Some(verdict)
}

/// The run shows a step that waits for the user first, else the first one still running.
/// Returns whether that changed the run.
fn show_active(run: &mut WorkflowRun) -> bool {
    let shown = run
        .current()
        .iter()
        .filter(|s| s.status.is_active())
        .min_by_key(|s| s.status != RunStatus::Waiting)
        .map(|s| (s.status, s.message.clone()));
    match shown {
        Some((status, message)) if (status, &message) != (run.status, &run.message) => {
            run.status = status;
            run.message = message;
            true
        }
        _ => false,
    }
}

fn end_step(state: &AppState, step: &mut StepRun, status: RunStatus, message: Option<String>) {
    step.status = status;
    step.message = message;
    if let Some(id) = &step.session_id {
        if let Err(e) = state.projects.forget_session(id) {
            tracing::warn!("forgetting the session of a workflow step: {e:#}");
        }
    }
}

/// Starts the next step, or ends the run.
fn advance(app: &App, state: &AppState, mut run: WorkflowRun) -> WorkflowRun {
    let (status, message, keep_last) = match workflow_runs::next(&run.plan.steps, &run.steps) {
        Next::Done => (
            RunStatus::Done,
            run.steps.last().and_then(|s| s.message.clone()),
            false,
        ),
        Next::Fail(message) => (RunStatus::Failed, Some(message), true),
        Next::Start { step, attempt } => {
            close_step_chats(state, &run, false);
            let waits = matches!(run.plan.steps[step], Step::WaitForMe);
            let status = if waits {
                RunStatus::Waiting
            } else {
                RunStatus::Running
            };
            for branch in 0..run.plan.steps[step].branches().len() {
                run.steps.push(StepRun {
                    step,
                    branch,
                    attempt,
                    session_id: None,
                    profile_id: None,
                    expert_hash: None,
                    status,
                    message: waits.then(|| "Waits for your OK".into()),
                    output: None,
                    started_at: worki_core::jobs::now(),
                    finished_at: None,
                });
            }
            run.status = status;
            run.message = run.steps.last().and_then(|s| s.message.clone());
            let run = save(state, run);
            if !waits {
                launch_steps(app, run.clone());
            }
            return run;
        }
    };
    run.status = status;
    run.message = message;
    close_step_chats(state, &run, keep_last);
    save(state, run)
}

/// A run that moves on or ends closes its steps' chats; a failed one keeps the last step's, for
/// the user to look at.
fn close_step_chats(state: &AppState, run: &WorkflowRun, keep_last: bool) {
    let end = run.steps.len() - if keep_last { run.current().len() } else { 0 };
    let ids: HashSet<&String> = run.steps[..end]
        .iter()
        .filter_map(|s| s.session_id.as_ref())
        .collect();
    state.close_sessions(|s| ids.contains(&s.id));
}

/// Starts the chats of the current step's branches at the same time.
fn launch_steps(app: &App, run: WorkflowRun) {
    let id = run.id.clone();
    starting(app).insert(id.clone());
    let app = app.clone();
    crate::runtime::spawn(async move {
        let state = app.state::<AppState>();
        let results = futures_util::future::join_all(
            run.current()
                .iter()
                .map(|step| start_step(state, &run, step)),
        )
        .await;
        let mut run = state.projects.workflow_run(&run.id).unwrap_or(run);
        for (step, result) in run.current_mut().iter_mut().zip(results) {
            match result {
                Ok(started) => {
                    step.session_id = Some(started.session_id);
                    step.profile_id = Some(started.profile_id);
                    step.expert_hash = started.expert_hash;
                    step.message =
                        (!started.warnings.is_empty()).then(|| started.warnings.join("; "));
                }
                Err(message) => {
                    step.status = RunStatus::Failed;
                    step.message = Some(message);
                }
            }
        }
        save(state, run);
        starting(&app).remove(&id);
        rpc::changed(&app, &[Data::WorkflowRuns, Data::Jobs]);
    });
}

pub(crate) struct Started {
    pub session_id: String,
    profile_id: String,
    expert_hash: Option<String>,
    warnings: Vec<String>,
}

/// What a step's chat gets: its agent and settings, and the message that starts it.
pub(crate) struct Task {
    profile: String,
    model: String,
    effort: String,
    read_only: bool,
    pub body: String,
    input: String,
    expert_hash: Option<String>,
}

pub(crate) fn expert_task(state: &AppState, id: &str, input: &str) -> Result<Task, String> {
    let e: worki_core::definitions::Expert = state.projects.definitions().get(id).map_err(err)?;
    Ok(Task {
        profile: e.spec.agent,
        model: e.spec.model,
        effort: e.spec.effort,
        read_only: e.spec.permission == Permission::ReadOnly,
        body: e.spec.instructions,
        input: input.into(),
        expert_hash: Some(e.hash),
    })
}

fn task(state: &AppState, step: &Step) -> Result<Task, String> {
    match step {
        Step::Expert { expert, input, .. } => expert_task(state, expert, input),
        Step::Prompt {
            prompt,
            agent,
            model,
            effort,
            ..
        } => Ok(Task {
            profile: agent.clone(),
            model: model.clone(),
            effort: effort.clone(),
            read_only: false,
            body: prompt.clone(),
            input: String::new(),
            expert_hash: None,
        }),
        Step::WaitForMe | Step::Parallel { .. } => Err("This step needs no agent".into()),
    }
}

async fn start_step(
    state: &AppState,
    run: &WorkflowRun,
    step: &StepRun,
) -> Result<Started, String> {
    let task = task(state, run.step_of(step))?;
    let message = prompt(run, &task, run.previous_output().as_deref());
    start_task(state, &run.project_id, &run.worktree_path, &task, &message).await
}

/// Starts a chat with the task's agent and settings in `worktree`, and sends it `message`.
pub(crate) async fn start_task(
    state: &AppState,
    project_id: &str,
    worktree: &Path,
    task: &Task,
    message: &str,
) -> Result<Started, String> {
    let profile = chat_profile(state, &task.profile, "an expert")?;
    // Only Claude's chat refuses a permission mode it doesn't have; others would run with write access.
    if task.read_only && ChatAgent::of(&profile) != Some(ChatAgent::Claude) {
        return Err(format!(
            "{} has no read-only mode worki can set, so it can't run a read-only expert",
            profile.name
        ));
    }
    let info = start_chat(
        state,
        project_id.to_owned(),
        worktree.to_owned(),
        profile.id.clone(),
        None,
    )
    .await?;
    if task.read_only {
        let mode = ChatSetting::PermissionMode(READ_ONLY_MODE.into());
        if let Err(e) = state.sessions.change_setting(&info.id, &mode) {
            state.close_sessions(|s| s.id == info.id);
            return Err(format!("The read-only mode was not set: {e}"));
        }
    }
    let warnings = apply_chat_settings(
        state,
        &info.id,
        [
            ("Model", Some(ChatSetting::Model(task.model.clone()))),
            ("Effort", Some(ChatSetting::Effort(task.effort.clone()))),
        ],
    );
    state
        .sessions
        .send_message(&info.id, message, &[])
        .map_err(err)?;
    Ok(Started {
        session_id: info.id,
        profile_id: profile.id,
        expert_hash: task.expert_hash.clone(),
        warnings,
    })
}

/// The step's first message: the expert's instructions or the prompt, the run's and the step's
/// input, the previous step's final messages, then the result line every step must end with.
fn prompt(run: &WorkflowRun, task: &Task, previous: Option<&str>) -> String {
    let mut parts = vec![task.body.trim().to_owned()];
    let input: Vec<&str> = [run.plan.input.as_str(), task.input.as_str()]
        .into_iter()
        .map(str::trim)
        .filter(|t| !t.is_empty())
        .collect();
    if !input.is_empty() {
        parts.push(format!("## Your task\n\n{}", input.join("\n\n")));
    }
    if let Some(previous) = previous.map(str::trim).filter(|p| !p.is_empty()) {
        parts.push(format!("## The previous step ended with\n\n{previous}"));
    }
    parts.push(RESULT_INSTRUCTION.into());
    parts.join("\n\n")
}

/// The user's OK for a `wait_for: me` step: the run goes on.
pub fn approve(app: &App, state: &AppState, id: &str) -> CmdResult<WorkflowRun> {
    let mut run = state.projects.workflow_run(id).map_err(err)?;
    if !waits_for_me(&run) || !run.status.is_active() {
        return Err("The run isn't waiting for your OK".into());
    }
    for step in run.current_mut() {
        end_step(state, step, RunStatus::Done, Some("You said OK".into()));
    }
    run.seen = true;
    Ok(advance(app, state, run))
}

/// Ends a run the user stopped; its step's chat closes.
pub fn stop(state: &AppState, id: &str) -> CmdResult<WorkflowRun> {
    let mut run = state.projects.workflow_run(id).map_err(err)?;
    if !run.status.is_active() {
        return Ok(run);
    }
    let mut sessions = HashSet::new();
    for step in run
        .current_mut()
        .iter_mut()
        .filter(|s| s.status.is_active())
    {
        sessions.extend(step.session_id.clone());
        end_step(state, step, RunStatus::Failed, Some("Stopped".into()));
    }
    run.status = RunStatus::Failed;
    run.message = Some("You stopped the run".into());
    run.seen = true;
    state.close_sessions(|s| sessions.contains(&s.id));
    Ok(save(state, run))
}
