//! Agents ask experts: `list_experts` and `run_expert` on worki's MCP server (ADR 0017, 0024).

use std::path::Path;
use std::time::{Duration, Instant};

use worki_core::definitions::Permission;
use worki_core::jobs::RunStatus;
use worki_core::launch::DELEGATE_MAX_RUN_SECS;
use worki_pty::mcp::{Cancel, ToolOutcome};

use super::run::{expert_task, start_task};
use crate::jobs::status;
use crate::AppState;

/// The experts an agent can run, one per line.
pub fn list(state: &AppState) -> String {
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
pub fn run(
    state: &AppState,
    project_id: &str,
    worktree: &Path,
    expert: &str,
    task: &str,
    cancel: &Cancel,
) -> Result<ToolOutcome, String> {
    let expert_task = expert_task(state, expert, task)?;
    let message = format!(
        "{}\n\n## Your task\n\n{}",
        expert_task.body.trim(),
        task.trim()
    );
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
        let sessions = state.sessions.list();
        let session = sessions.iter().find(|s| s.id == id);
        let verdict = status::active(session);
        if !verdict.status.is_active() {
            let answer = session
                .and_then(|s| s.outcome.as_ref())
                .map(|o| o.text.trim().to_owned())
                .filter(|t| !t.is_empty());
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
