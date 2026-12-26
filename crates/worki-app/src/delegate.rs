//! Agents running other agents: every agent session gets worki's MCP server through a link into
//! its environment, and its `run_agent` tool runs another agent once on a task, there or in a
//! worktree of a project that allows it, and returns its final answer.

mod output;
mod run;

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use crate::App;
use serde_json::{json, Value};
use worki_core::launch::{
    delegate_request, mcp_link_command, takes_mcp, ChatAgent, DELEGATE_MAX_RUN_SECS,
};
use worki_core::{AgentProfile, DelegationAccess, Isolation, Project, Worktree};
use worki_isolation::LaunchRequest;
use worki_pty::mcp::{Call, McpLink, ToolOutcome, ToolSpec, Tools};

use crate::sessions::{prepare, Prepared};
use crate::workflows::ask;
use crate::{blocking, err, AppState, State};
use run::run;

#[derive(Default)]
pub struct McpLinks(Mutex<HashMap<String, McpLink>>);

impl McpLinks {
    fn links(&self) -> std::sync::MutexGuard<'_, HashMap<String, McpLink>> {
        self.0.lock().unwrap_or_else(|e| e.into_inner())
    }

    fn insert(&self, id: &str, link: McpLink) {
        let old = self.links().insert(id.to_owned(), link);
        end_in_background(old);
    }

    /// Ends the session's link, if it has one, without waiting for it.
    pub fn end(&self, id: &str) {
        let old = self.links().remove(id);
        end_in_background(old);
    }
}

fn end_in_background(link: Option<McpLink>) {
    if let Some(link) = link {
        std::thread::spawn(move || drop(link));
    }
}

/// Starts the session's link to worki's MCP server where its agent runs. `false` when the agent
/// can't use it or the link didn't come up; the session then starts without it.
pub async fn start_link(
    state: &AppState,
    project: &Project,
    worktree: &Path,
    isolation: &Isolation,
    profile: Option<&AgentProfile>,
    id: &str,
) -> bool {
    if !profile.is_some_and(takes_mcp) {
        return false;
    }
    let req = LaunchRequest {
        cwd: worktree.into(),
        command: Some(mcp_link_command(id)),
        interactive: false,
        stdin: true,
        env: Vec::new(),
        session: None,
    };
    let tools = Arc::new(Delegation {
        app: state.app.clone(),
        session: id.to_owned(),
        project_id: project.id.clone(),
        worktree: worktree.to_owned(),
    });
    let isolation = isolation.clone();
    let started = blocking(move || {
        let launch = isolation.backend().launch(&req)?;
        McpLink::start(launch.command(), tools, Duration::from_secs(60))
    })
    .await;
    match started {
        Ok(link) => {
            state.app.state::<McpLinks>().insert(id, link);
            true
        }
        Err(e) => {
            tracing::warn!("starting the MCP link of session {id}: {e}");
            false
        }
    }
}

/// The tools of one agent session, which runs in `worktree` of `project_id`.
struct Delegation {
    app: App,
    session: String,
    project_id: String,
    worktree: PathBuf,
}

/// A worktree an agent may run tasks in, and the project it belongs to.
#[derive(Clone)]
struct Target {
    project: Project,
    worktree: Worktree,
}

/// The caller's own project first, then the projects that let the caller's agents in.
fn allowed_projects(
    projects: Vec<Project>,
    own: &str,
    access: impl Fn(&str) -> DelegationAccess,
) -> Vec<Project> {
    let mut allowed: Vec<Project> = projects
        .into_iter()
        .filter(|p| p.id == own || access(&p.id).lets_in(own))
        .collect();
    allowed.sort_by_key(|p| p.id != own);
    allowed
}

/// The worktree `project` and `worktree` name: the caller's own when neither is given, a
/// project's main checkout when only it is.
fn pick<'a>(
    targets: &'a [Target],
    own_project: &str,
    own_worktree: &Path,
    project: Option<&str>,
    worktree: Option<&str>,
) -> Option<&'a Target> {
    targets
        .iter()
        .filter(|t| match project {
            Some(name) => t.project.id == name || t.project.name.eq_ignore_ascii_case(name),
            None => t.project.id == own_project,
        })
        .find(|t| match worktree {
            Some(name) => {
                Path::new(name) == t.worktree.path
                    || t.worktree.path.file_name().is_some_and(|f| f == name)
                    || t.worktree.branch.as_deref() == Some(name)
            }
            None if project.is_none() => t.worktree.path == own_worktree,
            None => t.worktree.is_main,
        })
}

impl Delegation {
    fn state(&self) -> State<'_, AppState> {
        self.app.state::<AppState>()
    }

    fn agents(&self) -> Vec<AgentProfile> {
        self.state()
            .projects
            .agent_settings()
            .map(|s| s.profiles)
            .unwrap_or_default()
            .into_iter()
            .filter(takes_mcp)
            .collect()
    }

    fn allowed_projects(&self) -> Vec<Project> {
        let projects = &self.state().projects;
        let environments = projects.project_environments().unwrap_or_default();
        allowed_projects(
            projects.list_projects().unwrap_or_default(),
            &self.project_id,
            |id| {
                environments
                    .get(id)
                    .map(|e| e.delegation.clone())
                    .unwrap_or_default()
            },
        )
    }

    fn targets(&self, projects: Vec<Project>) -> Vec<Target> {
        let service = &self.state().projects;
        projects
            .into_iter()
            .flat_map(|project| {
                let worktrees = crate::runtime::block_on(service.list_worktrees(&project.id))
                    .unwrap_or_default();
                worktrees.into_iter().map(move |worktree| Target {
                    project: project.clone(),
                    worktree,
                })
            })
            .collect()
    }

    fn describe(&self, worktree: &Worktree) -> String {
        let mut text = worktree
            .path
            .file_name()
            .map(|f| f.to_string_lossy().into_owned())
            .unwrap_or_default();
        if let Some(branch) = &worktree.branch {
            text.push_str(&format!(" (branch {branch})"));
        }
        if worktree.path == self.worktree {
            text.push_str(" — yours");
        }
        text
    }

    fn target(&self, project: Option<&str>, worktree: Option<&str>) -> Result<Target, String> {
        let allowed = self.allowed_projects();
        let named: Vec<Project> = allowed
            .iter()
            .filter(|p| match project {
                Some(name) => p.id == name || p.name.eq_ignore_ascii_case(name),
                None => p.id == self.project_id,
            })
            .cloned()
            .collect();
        let candidates = self.targets(named);
        pick(
            &candidates,
            &self.project_id,
            &self.worktree,
            project,
            worktree,
        )
        .cloned()
        .ok_or_else(|| {
            format!(
                "No such worktree you may run tasks in. These are:\n{}",
                self.list_projects()
            )
        })
    }

    fn list_projects(&self) -> String {
        let projects = self.allowed_projects();
        let targets = self.targets(projects.clone());
        let mut text = String::new();
        for project in &projects {
            let worktrees = targets
                .iter()
                .filter(|t| t.project.id == project.id)
                .map(|t| self.describe(&t.worktree))
                .collect::<Vec<_>>()
                .join("; ");
            let whose = if project.id == self.project_id {
                "yours"
            } else {
                "another project"
            };
            text.push_str(&format!("- {} ({whose}): {worktrees}\n", project.name));
        }
        text.push_str(
            "Other projects aren't in your environment: to see or change their code, call \
`run_agent` with their name as `project`.",
        );
        text
    }

    fn run_expert(&self, args: &Value, call: &Call) -> Result<ToolOutcome, String> {
        let text = |key: &str| args[key].as_str().filter(|s| !s.trim().is_empty());
        let expert = text("expert").ok_or("Name the expert to run.")?;
        let task = text("task").ok_or("Give the expert a task.")?;
        ask::run_expert(
            self.state(),
            &self.project_id,
            &self.worktree,
            expert,
            task,
            &call.cancel,
        )
    }

    fn run_workflow(&self, args: &Value, call: &Call) -> Result<ToolOutcome, String> {
        let workflow = args["workflow"]
            .as_str()
            .ok_or("Name the workflow to run.")?;
        ask::run_workflow(
            self.state(),
            &self.project_id,
            &self.worktree,
            workflow,
            args["input"].as_str().unwrap_or_default(),
            &call.cancel,
            |step| self.report(call, step),
        )
    }

    /// Shows the caller what its call does: its MCP client, and its chat, as Claude and Codex
    /// don't pass an MCP server's progress on to worki.
    fn report(&self, call: &Call, text: &str) {
        call.progress(text);
        if let Some(id) = &call.tool_call_id {
            let sessions = &self.state().sessions;
            sessions.tool_progress(&self.session, id, text).ok();
        }
    }

    fn run_agent(&self, args: &Value, call: &Call) -> Result<ToolOutcome, String> {
        let text = |key: &str| args[key].as_str().filter(|s| !s.trim().is_empty());
        let task = text("task").ok_or("Give the agent a task.")?;
        let wanted = text("agent").ok_or("Name the agent to run.")?;
        let agents = self.agents();
        let profile = agents
            .iter()
            .find(|p| p.id == wanted)
            .or_else(|| agents.iter().find(|p| p.executable() == Some(wanted)))
            .ok_or_else(|| {
                let ids: Vec<&str> = agents.iter().map(|p| p.id.as_str()).collect();
                format!("No agent {wanted}. These are: {}", ids.join(", "))
            })?
            .clone();
        let target = self.target(text("project"), text("worktree"))?;
        self.report(call, "Getting its environment ready");
        let state = self.state();
        let Prepared {
            isolation,
            env,
            confined,
            ..
        } = crate::runtime::block_on(prepare(
            state,
            &target.project.id,
            &target.worktree.path,
            Some(&profile.id),
            None,
        ))?;
        let req = delegate_request(&profile, confined, &target.worktree.path, env, task)
            .ok_or_else(|| format!("{} can't take tasks from other agents", profile.name))?;
        let launch = isolation.backend().launch(&req).map_err(err)?;
        let agent = ChatAgent::of(&profile);
        let signed_out = agent.and_then(crate::sessions::acp_agent).map(|acp| {
            format!(
                "{} isn't signed in where it runs, so it was stopped. {}",
                profile.name,
                acp.sign_in_hint(isolation.is_container())
            )
        });
        run(
            launch.command(),
            agent,
            Duration::from_secs(DELEGATE_MAX_RUN_SECS),
            &call.cancel,
            signed_out.as_deref(),
            |step| self.report(call, step),
        )
    }
}

impl Tools for Delegation {
    fn list(&self) -> Vec<ToolSpec> {
        let agents = self.agents();
        let ids: Vec<Value> = agents.iter().map(|p| Value::from(p.id.as_str())).collect();
        let names = agents
            .iter()
            .map(|p| format!("`{}` ({})", p.id, p.name))
            .collect::<Vec<_>>()
            .join(", ");
        vec![
            ToolSpec {
                name: "run_agent".into(),
                description: format!(
                "Runs another coding agent once on a task and returns its final answer. It works \
on its own, without this conversation, so give it everything it needs. For a task in your own \
worktree that doesn't need a different agent, use your built-in subagents instead, if you have \
them. Agents: {names}. \
`list_projects` names the projects and worktrees it can run in."
            ),
                input_schema: json!({
                    "type": "object",
                    "properties": {
                        "agent": { "type": "string", "enum": ids, "description": "The agent to run." },
                        "task": { "type": "string", "description": "What to do, with all the context it needs." },
                        "project": { "type": "string", "description": "Project to run in, by name. Default: yours." },
                        "worktree": { "type": "string", "description": "Worktree folder, branch or path. Default: yours, or the project's main checkout." },
                    },
                    "required": ["agent", "task"],
                }),
            },
            ToolSpec {
                name: "run_expert".into(),
                description:
                    "Runs one of the user's experts on a task, in your worktree, and \
returns its final answer. An expert is a skill with its own agent, model and permissions; it works \
in a new chat without this conversation, so give it everything it needs. `list_experts` names them."
                        .into(),
                input_schema: json!({
                    "type": "object",
                    "properties": {
                        "expert": { "type": "string", "description": "The expert's id, from `list_experts`." },
                        "task": { "type": "string", "description": "What to do, with all the context it needs." },
                    },
                    "required": ["expert", "task"],
                }),
            },
            ToolSpec {
                name: "list_experts".into(),
                description:
                    "Lists the user's experts that `run_expert` can run, with what each does."
                        .into(),
                input_schema: json!({ "type": "object", "properties": {} }),
            },
            ToolSpec {
                name: "run_workflow".into(),
                description: "Runs one of the user's workflows in your worktree, waits for it to end \
and returns its last step's final answer. Its steps are new chats without this conversation, and \
some may edit files, so don't change files while it runs. It may wait for the user's OK, which only \
the user gives, in worki. `list_workflows` names them."
                    .into(),
                input_schema: json!({
                    "type": "object",
                    "properties": {
                        "workflow": { "type": "string", "description": "The workflow's id, from `list_workflows`." },
                        "input": { "type": "string", "description": "Given to every step: what to work on, with all the context they need." },
                    },
                    "required": ["workflow"],
                }),
            },
            ToolSpec {
                name: "list_workflows".into(),
                description: "Lists the user's workflows that `run_workflow` can run, with their steps."
                    .into(),
                input_schema: json!({ "type": "object", "properties": {} }),
            },
            ToolSpec {
                name: "list_projects".into(),
                description: "Lists the projects and worktrees `run_agent` can run in: yours and \
the other projects that let your agents in."
                    .into(),
                input_schema: json!({ "type": "object", "properties": {} }),
            },
        ]
    }

    fn call(&self, name: &str, args: Value, call: &Call) -> ToolOutcome {
        match name {
            "run_agent" => self
                .run_agent(&args, call)
                .unwrap_or_else(ToolOutcome::error),
            "list_projects" => ToolOutcome::ok(self.list_projects()),
            "run_expert" => self
                .run_expert(&args, call)
                .unwrap_or_else(ToolOutcome::error),
            "list_experts" => ToolOutcome::ok(ask::list_experts(self.state())),
            "run_workflow" => self
                .run_workflow(&args, call)
                .unwrap_or_else(ToolOutcome::error),
            "list_workflows" => ToolOutcome::ok(ask::list_workflows(self.state())),
            _ => ToolOutcome::error(format!("worki has no tool {name}")),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn project(id: &str) -> Project {
        Project {
            id: id.into(),
            name: id.to_uppercase(),
            repo_path: PathBuf::from(format!("/{id}")),
            kind: Default::default(),
            worktree_root: PathBuf::from(format!("/{id}-wt")),
            default_base: "main".into(),
            isolation: Default::default(),
            setup_script: None,
            remote: None,
        }
    }

    fn target(id: &str, path: &str, branch: &str, is_main: bool) -> Target {
        Target {
            project: project(id),
            worktree: Worktree {
                path: path.into(),
                branch: Some(branch.into()),
                base: None,
                head: String::new(),
                is_main,
                locked: false,
                prunable: false,
            },
        }
    }

    #[test]
    fn other_projects_are_targets_only_once_they_let_the_caller_in() {
        let all = || vec![project("a"), project("b"), project("c")];
        let ids = |projects: Vec<Project>| projects.into_iter().map(|p| p.id).collect::<Vec<_>>();
        assert_eq!(
            ids(allowed_projects(all(), "b", |_| DelegationAccess::None)),
            ["b"]
        );
        let access = |id: &str| match id {
            "a" => DelegationAccess::Projects {
                projects: vec!["b".into()],
            },
            "c" => DelegationAccess::Projects {
                projects: vec!["a".into()],
            },
            _ => DelegationAccess::None,
        };
        assert_eq!(ids(allowed_projects(all(), "b", access)), ["b", "a"]);
    }

    #[test]
    fn picks_the_callers_worktree_or_a_projects_main_checkout() {
        let targets = [
            target("a", "/a", "main", true),
            target("a", "/a-wt/fix", "fix", false),
            target("b", "/b", "main", true),
            target("b", "/b-wt/feat", "feat", false),
        ];
        let path = |found: Option<&Target>| found.map(|t| t.worktree.path.clone());
        let own = Path::new("/a-wt/fix");
        assert_eq!(
            path(pick(&targets, "a", own, None, None)),
            Some("/a-wt/fix".into())
        );
        assert_eq!(
            path(pick(&targets, "a", own, None, Some("main"))),
            Some("/a".into())
        );
        assert_eq!(
            path(pick(&targets, "a", own, Some("B"), None)),
            Some("/b".into())
        );
        assert_eq!(
            path(pick(&targets, "a", own, Some("b"), Some("feat"))),
            Some("/b-wt/feat".into())
        );
        assert_eq!(path(pick(&targets, "a", own, Some("c"), None)), None);
        assert_eq!(path(pick(&targets, "a", own, None, Some("feat"))), None);
    }
}
