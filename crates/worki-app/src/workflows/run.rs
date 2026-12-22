//! Moves workflow runs on: each step is a chat started through `start_chat`, and the next step
//! starts when it ends (ADR 0024).

use std::collections::HashSet;
use std::path::Path;
use std::sync::Mutex;

use worki_core::definitions::{Expert, Permission, Step};
use worki_core::jobs::RunStatus;
use worki_core::launch::ChatAgent;
use worki_core::workflow_runs::{self, Next, StepRun, WorkflowRun};
use worki_pty::chat::ChatSetting;
use worki_pty::SessionInfo;

use crate::jobs::{result::RESULT_INSTRUCTION, status};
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
    let s = app.state::<Starting>();
    s.0.lock().unwrap_or_else(|e| e.into_inner())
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

/// Runs still active from the last time worki ran lost their step's chat when it quit.
pub fn interrupt(state: &AppState) {
    for mut run in state.projects.active_workflow_runs().unwrap_or_default() {
        let waiting = matches!(
            run.current().map(|s| &run.plan.steps[s.step]),
            Some(Step::WaitForMe)
        );
        if waiting {
            continue;
        }
        if let Some(step) = run.current_mut() {
            step.status = RunStatus::Failed;
            step.message = Some(match step.session_id {
                Some(_) => CLOSED.into(),
                None => NEVER_STARTED.into(),
            });
        }
        run.status = RunStatus::Failed;
        run.message = Some(CLOSED.into());
        save(state, run);
    }
}

/// Moves every active run on from what its step's chat does now. Returns whether anything changed.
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
        if starting(app).contains(&run.id) {
            continue;
        }
        let Some(step) = run.current().cloned() else {
            advance(app, state, run);
            changed = true;
            continue;
        };
        if matches!(run.plan.steps[step.step], Step::WaitForMe) {
            continue;
        }
        let Some(session_id) = step.session_id.clone() else {
            end_step(
                state,
                &mut run,
                RunStatus::Failed,
                Some(NEVER_STARTED.into()),
                None,
            );
            advance(app, state, run);
            changed = true;
            continue;
        };
        let session = sessions.iter().find(|s| s.id == session_id);
        let verdict = status::active(session);
        if verdict.status.is_active() {
            if verdict.status != step.status || verdict.message != step.message {
                let current = run.current_mut().expect("a current step");
                current.status = verdict.status;
                current.message = verdict.message.clone();
                run.status = verdict.status;
                run.message = verdict.message;
                save(state, run);
                changed = true;
            }
            continue;
        }
        let output = session
            .and_then(|s| s.outcome.as_ref())
            .map(|o| o.text.clone());
        end_step(state, &mut run, verdict.status, verdict.message, output);
        if verdict.status == RunStatus::Done {
            state.close_sessions(|s| s.id == session_id);
        }
        advance(app, state, run);
        changed = true;
    }
    changed
}

fn end_step(
    state: &AppState,
    run: &mut WorkflowRun,
    status: RunStatus,
    message: Option<String>,
    output: Option<String>,
) {
    let Some(step) = run.current_mut() else {
        return;
    };
    step.status = status;
    step.message = message;
    step.output = output;
    if let Some(id) = &step.session_id {
        if let Err(e) = state.projects.forget_session(id) {
            tracing::warn!("forgetting the session of a workflow step: {e:#}");
        }
    }
}

/// Starts the next step, or ends the run.
fn advance(app: &App, state: &AppState, mut run: WorkflowRun) -> WorkflowRun {
    match workflow_runs::next(&run.plan.steps, &run.steps) {
        Next::Done => {
            run.status = RunStatus::Done;
            run.message = run.steps.last().and_then(|s| s.message.clone());
            close_step_chats(state, &run, false);
            save(state, run)
        }
        Next::Fail(message) => {
            run.status = RunStatus::Failed;
            run.message = Some(message);
            close_step_chats(state, &run, true);
            save(state, run)
        }
        Next::Start { step, attempt } => {
            let waits = matches!(run.plan.steps[step], Step::WaitForMe);
            let status = if waits {
                RunStatus::Waiting
            } else {
                RunStatus::Running
            };
            run.steps.push(StepRun {
                step,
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
            run.status = status;
            run.message = run.steps.last().and_then(|s| s.message.clone());
            let run = save(state, run);
            if !waits {
                launch_step(app, run.clone());
            }
            run
        }
    }
}

/// A run that ends closes its steps' chats; a failed one keeps the last, for the user to look at.
fn close_step_chats(state: &AppState, run: &WorkflowRun, keep_last: bool) {
    let last = run.current().and_then(|s| s.session_id.clone());
    let ids: HashSet<String> = run
        .steps
        .iter()
        .filter_map(|s| s.session_id.clone())
        .filter(|id| !(keep_last && Some(id) == last.as_ref()))
        .collect();
    state.close_sessions(|s| ids.contains(&s.id));
}

fn launch_step(app: &App, run: WorkflowRun) {
    let id = run.id.clone();
    starting(app).insert(id.clone());
    let app = app.clone();
    crate::runtime::spawn(async move {
        let state = app.state::<AppState>();
        let result = start_step(state, &run).await;
        let mut run = state.projects.workflow_run(&run.id).unwrap_or(run);
        if let Some(step) = run.current_mut() {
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

struct Started {
    session_id: String,
    profile_id: String,
    expert_hash: Option<String>,
    warnings: Vec<String>,
}

struct Agent {
    profile: String,
    model: String,
    effort: String,
    read_only: bool,
}

async fn start_step(state: &AppState, run: &WorkflowRun) -> Result<Started, String> {
    let current = run.current().ok_or("The run has no step to start")?;
    let step = &run.plan.steps[current.step];
    let expert = match step {
        Step::Expert { expert, .. } => {
            Some(state.projects.definitions().expert(expert).map_err(err)?)
        }
        _ => None,
    };
    let agent = match (step, &expert) {
        (_, Some(e)) => Agent {
            profile: e.spec.agent.clone(),
            model: e.spec.model.clone(),
            effort: e.spec.effort.clone(),
            read_only: e.spec.permission == Permission::ReadOnly,
        },
        (
            Step::Prompt {
                agent,
                model,
                effort,
                ..
            },
            None,
        ) => Agent {
            profile: agent.clone(),
            model: model.clone(),
            effort: effort.clone(),
            read_only: false,
        },
        _ => return Err("This step needs no agent".into()),
    };
    let settings = state.projects.agent_settings().map_err(err)?;
    let profile = settings
        .profile(&agent.profile)
        .cloned()
        .ok_or_else(|| format!("There is no agent \"{}\" in the settings", agent.profile))?;
    ChatAgent::of(&profile).ok_or_else(|| {
        format!(
            "{} can't run as a chat, so it can't run a workflow step",
            profile.name
        )
    })?;
    let info = start_chat(
        state,
        run.project_id.clone(),
        run.worktree_path.clone(),
        profile.id.clone(),
        None,
    )
    .await?;
    let warnings = apply_settings(state, &info.id, &agent, &profile.name)?;
    let previous = run
        .steps
        .iter()
        .rev()
        .nth(1)
        .and_then(|s| s.output.as_deref());
    let message = prompt(run, step, expert.as_ref(), previous);
    state
        .sessions
        .send_message(&info.id, &message, &[])
        .map_err(err)?;
    Ok(Started {
        session_id: info.id,
        profile_id: profile.id,
        expert_hash: expert.map(|e| e.hash),
        warnings,
    })
}

fn apply_settings(
    state: &AppState,
    session: &str,
    agent: &Agent,
    name: &str,
) -> Result<Vec<String>, String> {
    if agent.read_only {
        let mode = ChatSetting::PermissionMode(READ_ONLY_MODE.into());
        if state.sessions.change_setting(session, &mode).is_err() {
            state.close_sessions(|s| s.id == session);
            return Err(format!(
                "{name} has no read-only mode, so it can't run a read-only expert"
            ));
        }
    }
    Ok([
        ("Model", ChatSetting::Model(agent.model.clone())),
        ("Effort", ChatSetting::Effort(agent.effort.clone())),
    ]
    .into_iter()
    .filter_map(|(label, setting)| {
        let e = state.sessions.change_setting(session, &setting).err()?;
        Some(format!("{label} not set: {e}"))
    })
    .collect())
}

/// The step's first message: the expert's instructions or the prompt, the run's and the step's
/// input, the previous step's final message, then the result line every step must end with.
fn prompt(
    run: &WorkflowRun,
    step: &Step,
    expert: Option<&Expert>,
    previous: Option<&str>,
) -> String {
    let (body, input) = match (step, expert) {
        (Step::Expert { input, .. }, Some(e)) => (e.spec.instructions.as_str(), input.as_str()),
        (Step::Prompt { prompt, .. }, _) => (prompt.as_str(), ""),
        _ => ("", ""),
    };
    let mut parts = vec![body.trim().to_owned()];
    let task: Vec<&str> = [run.plan.input.as_str(), input]
        .into_iter()
        .map(str::trim)
        .filter(|t| !t.is_empty())
        .collect();
    if !task.is_empty() {
        parts.push(format!("## Your task\n\n{}", task.join("\n\n")));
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
    let waits = matches!(
        run.current()
            .filter(|s| s.status.is_active())
            .map(|s| &run.plan.steps[s.step]),
        Some(Step::WaitForMe)
    );
    if !waits {
        return Err("The run isn't waiting for your OK".into());
    }
    end_step(
        state,
        &mut run,
        RunStatus::Done,
        Some("You said OK".into()),
        None,
    );
    run.seen = true;
    Ok(advance(app, state, run))
}

/// Ends a run the user stopped; its step's chat closes.
pub fn stop(state: &AppState, id: &str) -> CmdResult<WorkflowRun> {
    let mut run = state.projects.workflow_run(id).map_err(err)?;
    if !run.status.is_active() {
        return Ok(run);
    }
    let session = run.current().and_then(|s| s.session_id.clone());
    end_step(
        state,
        &mut run,
        RunStatus::Failed,
        Some("Stopped".into()),
        None,
    );
    run.status = RunStatus::Failed;
    run.message = Some("You stopped the run".into());
    run.seen = true;
    if let Some(session) = session {
        state.close_sessions(|s| s.id == session);
    }
    Ok(save(state, run))
}
