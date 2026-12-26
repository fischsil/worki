//! Agents run experts and workflows: `run_expert`, `run_workflow` and their lists on worki's MCP
//! server (ADR 0017, 0024).

use std::path::Path;
use std::time::{Duration, Instant};

use worki_core::definitions::{Permission, Step};
use worki_core::jobs::RunStatus;
use worki_core::launch::DELEGATE_MAX_RUN_SECS;
use worki_core::workflow_runs::WorkflowRun;
use worki_pty::mcp::{Cancel, ToolOutcome};

use super::run::{self, expert_task, start_task, task_message};
use crate::rpc::{self, Data};
use crate::{chat_task, err, AppState};

/// The experts an agent can run, one per line.
pub fn list_experts(state: &AppState) -> String {
    let experts = state.projects.experts();
    if experts.is_empty() {
        return "There are no experts yet. The user writes them on worki's Experts screen.".into();
    }
    experts
        .iter()
        .map(|e| {
            format!(
                "- `{}`: {}. {} ({})",
                e.id,
                e.spec.name,
                e.spec.description,
                match e.spec.permission {
                    Permission::ReadOnly => "read only",
                    Permission::EditFiles => "edits files",
                }
            )
        })
        .collect::<Vec<_>>()
        .join("\n")
}

/// Runs the expert in a new chat in `worktree`, beside the caller's, and returns its final answer.
/// The chat closes when it answers; a failed one stays open for the user to look at.
pub fn run_expert(
    state: &AppState,
    project_id: &str,
    worktree: &Path,
    expert: &str,
    task: &str,
    cancel: &Cancel,
) -> Result<ToolOutcome, String> {
    let expert_task = expert_task(state, expert, task)?;
    let message = task_message(&expert_task, "", None);
    let started = crate::runtime::block_on(start_task(
        state,
        project_id,
        worktree,
        &expert_task,
        &message,
    ))?;
    let id = started.session_id;
    let end = |outcome: ToolOutcome| {
        if let Err(e) = state.projects.forget_session(&id) {
            tracing::warn!("forgetting the session of an expert: {e:#}");
        }
        outcome
    };
    let deadline = Instant::now() + Duration::from_secs(DELEGATE_MAX_RUN_SECS);
    loop {
        let stopped = if cancel.is_cancelled() {
            Some("It was cancelled.")
        } else if Instant::now() > deadline {
            Some("It ran out of time and was stopped.")
        } else {
            None
        };
        if let Some(why) = stopped {
            state.close_sessions(|s| s.id == id);
            return Ok(end(ToolOutcome::error(why)));
        }
        let (verdict, answer) =
            chat_task::outcome(state.sessions.list().iter().find(|s| s.id == id));
        if !verdict.status.is_active() {
            if verdict.status == RunStatus::Done {
                state.close_sessions(|s| s.id == id);
                return Ok(end(ToolOutcome::ok(answer.unwrap_or_else(|| {
                    "The expert finished without an answer.".into()
                }))));
            }
            let why = verdict
                .message
                .unwrap_or_else(|| "The expert failed.".into());
            return Ok(end(ToolOutcome::error(match answer {
                Some(answer) => format!("{why}\n\n{answer}"),
                None => why,
            })));
        }
        std::thread::sleep(Duration::from_millis(500));
    }
}

/// The workflows an agent can run, one per line.
pub fn list_workflows(state: &AppState) -> String {
    let workflows = state.projects.workflows();
    if workflows.is_empty() {
        return "There are no workflows yet. The user makes them on worki's Workflows screen."
            .into();
    }
    workflows
        .iter()
        .map(|w| {
            let steps: Vec<String> = w.spec.steps.iter().map(Step::label).collect();
            format!("- `{}`: {}. Steps: {}", w.id, w.spec.name, steps.join(", "))
        })
        .collect::<Vec<_>>()
        .join("\n")
}

/// Runs the workflow in `worktree` and returns its last step's final answer. A cancelled call stops
/// the run; one that outlasts the call goes on without it.
pub fn run_workflow(
    state: &AppState,
    project_id: &str,
    worktree: &Path,
    workflow: &str,
    input: &str,
    cancel: &Cancel,
    report: impl Fn(&str),
) -> Result<ToolOutcome, String> {
    let workflow = state.projects.workflow(workflow).map_err(err)?;
    let app = &state.app;
    let id = run::start(app, state, project_id, worktree, &workflow, input, None)?.id;
    rpc::changed(app, &[Data::WorkflowRuns]);
    let deadline = Instant::now() + Duration::from_secs(DELEGATE_MAX_RUN_SECS);
    let mut reported = None;
    loop {
        if cancel.is_cancelled() {
            run::stop(state, &id)?;
            rpc::changed(app, &[Data::WorkflowRuns]);
            return Ok(ToolOutcome::error("It was cancelled."));
        }
        let run = state.projects.workflow_run(&id).map_err(err)?;
        if !run.status.is_active() {
            return Ok(outcome(run));
        }
        let progress = run.progress();
        if Instant::now() > deadline {
            return Ok(ToolOutcome::ok(format!(
                "The workflow still runs and goes on without you; don't start it again. {}. \
The user follows it on worki's Workflows screen.",
                progress.unwrap_or_else(|| "It is starting".into())
            )));
        }
        if progress != reported {
            if let Some(text) = &progress {
                report(text);
            }
            reported = progress;
        }
        std::thread::sleep(Duration::from_secs(2));
    }
}

fn outcome(run: WorkflowRun) -> ToolOutcome {
    let answer = run.last_output();
    let done = run.status == RunStatus::Done;
    let problem = if done {
        let failed = run.current().iter().find(|s| s.status == RunStatus::Failed);
        failed.map(|step| {
            let why = step.message.as_deref().unwrap_or("no reason given");
            format!("The workflow ended, but its last step failed: {why}")
        })
    } else {
        let why = run.message.as_deref().unwrap_or("A step failed");
        Some(format!("The workflow failed. worki told the user: {why}"))
    };
    let text = match (problem, answer) {
        (None, answer) => {
            answer.unwrap_or_else(|| "The workflow finished without an answer.".into())
        }
        (Some(problem), Some(answer)) => {
            format!("{problem}\n\nThe last answer of a step:\n\n{answer}")
        }
        (Some(problem), None) => problem,
    };
    if done {
        ToolOutcome::ok(text)
    } else {
        ToolOutcome::error(text)
    }
}
