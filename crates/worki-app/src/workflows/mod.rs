use crate::State;
use worki_core::definitions::{workflow, Expert, ExpertSpec, Workflow, WorkflowSpec};

use crate::{err, AppState, CmdResult};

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
