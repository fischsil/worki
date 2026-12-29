use std::path::PathBuf;

use crate::State;
use worki_core::definitions::{workflow, Expert, ExpertSpec, Workflow, WorkflowSpec};
use worki_core::workflow_runs::WorkflowRun;

use worki_core::service::Draft;
use worki_core::Writer;

use crate::activity::{track, Scope};
use crate::{err, AppState, CmdResult};

pub(crate) mod ask;
pub(crate) mod run;

#[worki_macros::command]
pub fn list_experts(state: State<'_, AppState>) -> Vec<Expert> {
    state.projects.experts()
}

#[worki_macros::command]
pub fn expert_text(state: State<'_, AppState>, id: String) -> CmdResult<String> {
    state.projects.expert_text(&id).map_err(err)
}

#[worki_macros::command(changes(Experts))]
pub fn save_expert(
    state: State<'_, AppState>,
    id: Option<String>,
    spec: ExpertSpec,
) -> CmdResult<Expert> {
    state
        .projects
        .save_expert(id.as_deref(), &spec)
        .map_err(err)
}

#[worki_macros::command(changes(Experts))]
pub fn save_expert_text(
    state: State<'_, AppState>,
    id: Option<String>,
    text: String,
) -> CmdResult<Expert> {
    state
        .projects
        .save_expert_text(id.as_deref(), &text)
        .map_err(err)
}

#[worki_macros::command(changes(Experts))]
pub fn delete_expert(state: State<'_, AppState>, id: String) -> CmdResult<()> {
    state.projects.delete_expert(&id).map_err(err)
}

#[worki_macros::command]
pub fn list_workflows(state: State<'_, AppState>) -> Vec<Workflow> {
    state.projects.workflows()
}

#[worki_macros::command(changes(Workflows))]
pub fn save_workflow(
    state: State<'_, AppState>,
    id: Option<String>,
    spec: WorkflowSpec,
) -> CmdResult<Workflow> {
    state
        .projects
        .save_workflow(id.as_deref(), &spec)
        .map_err(err)
}

#[worki_macros::command(changes(Workflows))]
pub fn delete_workflow(state: State<'_, AppState>, id: String) -> CmdResult<()> {
    state.projects.delete_workflow(&id).map_err(err)
}

/// The YAML the editor shows for `spec`.
#[worki_macros::command]
pub fn workflow_yaml(spec: WorkflowSpec) -> CmdResult<String> {
    workflow::render(&spec).map_err(err)
}

/// The editor's YAML as steps; only the checks that need nothing else run.
#[worki_macros::command]
pub fn parse_workflow_yaml(text: String) -> CmdResult<WorkflowSpec> {
    workflow::parse(&text).map_err(err)
}

#[worki_macros::command]
pub fn list_workflow_runs(state: State<'_, AppState>) -> CmdResult<Vec<WorkflowRun>> {
    let mut runs = state.projects.workflow_runs().map_err(err)?;
    runs.iter_mut().for_each(without_outputs);
    Ok(runs)
}

/// A step's final message is only for the later steps; the UI never shows it.
fn without_outputs(run: &mut WorkflowRun) {
    run.steps.iter_mut().for_each(|s| s.output = None);
}

#[worki_macros::command]
pub fn job_workflow_run(
    state: State<'_, AppState>,
    job_run_id: String,
) -> CmdResult<Option<WorkflowRun>> {
    state
        .projects
        .workflow_run_of_job_run(&job_run_id)
        .map(|run| {
            run.map(|mut run| {
                without_outputs(&mut run);
                run
            })
        })
        .map_err(err)
}

#[worki_macros::command(changes(WorkflowRuns))]
pub fn run_workflow(
    state: State<'_, AppState>,
    project_id: String,
    worktree_path: PathBuf,
    workflow_id: String,
    input: String,
) -> CmdResult<WorkflowRun> {
    run::start(
        &state.app,
        state,
        &project_id,
        &worktree_path,
        &state.projects.workflow(&workflow_id).map_err(err)?,
        &input,
        None,
    )
}

#[worki_macros::command(changes(WorkflowRuns, Jobs))]
pub fn approve_workflow_run(state: State<'_, AppState>, id: String) -> CmdResult<WorkflowRun> {
    run::approve(&state.app, state, &id)
}

#[worki_macros::command(changes(WorkflowRuns, Jobs))]
pub fn stop_workflow_run(state: State<'_, AppState>, id: String) -> CmdResult<WorkflowRun> {
    run::stop(state, &id)
}

#[worki_macros::command(changes(WorkflowRuns))]
pub fn dismiss_workflow_run(state: State<'_, AppState>, id: String) -> CmdResult<()> {
    state.projects.dismiss_workflow_run(&id).map_err(err)
}

#[worki_macros::command]
pub async fn draft_expert(
    state: State<'_, AppState>,
    worktree_path: PathBuf,
    instructions: String,
    request: String,
    current: String,
    writer: Writer,
) -> CmdResult<String> {
    let scope = Scope::worktree(&worktree_path);
    track(
        state.app.clone(),
        "Write an expert",
        scope,
        |_| async move {
            let draft = Draft {
                worktree: &worktree_path,
                instructions: &instructions,
                request: &request,
            };
            state
                .projects
                .draft_expert(&draft, &current, &writer)
                .await
                .map_err(err)
        },
    )
    .await
}

#[worki_macros::command]
pub async fn draft_workflow(
    state: State<'_, AppState>,
    worktree_path: PathBuf,
    instructions: String,
    request: String,
    current: Option<WorkflowSpec>,
    writer: Writer,
) -> CmdResult<WorkflowSpec> {
    let scope = Scope::worktree(&worktree_path);
    track(
        state.app.clone(),
        "Write a workflow",
        scope,
        |_| async move {
            let draft = Draft {
                worktree: &worktree_path,
                instructions: &instructions,
                request: &request,
            };
            state
                .projects
                .draft_workflow(&draft, current.as_ref(), &writer)
                .await
                .map_err(err)
        },
    )
    .await
}
