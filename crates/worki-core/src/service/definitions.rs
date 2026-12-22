use std::collections::HashMap;
use std::path::Path;

use super::ProjectService;
use crate::definitions::{
    expert, workflow, Definitions, Expert, ExpertSpec, Permission, Step, Workflow, WorkflowSpec,
};
use crate::prompt::Part;
use crate::{Error, Result, Writer};

const EXPERT_ANSWER: &str = "Answer with only the complete SKILL.md file: its frontmatter between --- lines, then the instructions, and nothing else.";
const WORKFLOW_ANSWER: &str = "Answer with only the complete workflow YAML file and nothing else.";

/// The answer without a Markdown code fence around it.
fn unfenced(answer: &str) -> String {
    let text = answer.trim();
    let Some(rest) = text.strip_prefix("```") else {
        return format!("{text}\n");
    };
    let body = rest.split_once('\n').map_or("", |(_, body)| body);
    format!("{}\n", body.trim_end().trim_end_matches("```").trim_end())
}

impl ProjectService {
    pub fn definitions(&self) -> &Definitions {
        &self.definitions
    }

    pub fn experts(&self) -> Vec<Expert> {
        self.definitions.experts()
    }

    pub fn expert_text(&self, id: &str) -> Result<String> {
        self.definitions.expert_text(id)
    }

    fn check_agent(&self, agent: &str) -> Result<()> {
        self.check_agents([agent])
    }

    fn check_agents<'a>(&self, agents: impl IntoIterator<Item = &'a str>) -> Result<()> {
        let settings = self.agent_settings()?;
        match agents.into_iter().find(|a| settings.profile(a).is_none()) {
            None => Ok(()),
            Some(agent) => Err(Error::Definition(format!(
                "there is no agent \"{agent}\" in the settings"
            ))),
        }
    }

    pub fn save_expert(&self, id: Option<&str>, spec: &ExpertSpec) -> Result<Expert> {
        self.check_agent(&spec.agent)?;
        self.definitions.save_expert(id, spec)
    }

    pub fn save_expert_text(&self, id: Option<&str>, text: &str) -> Result<Expert> {
        self.check_agent(&crate::definitions::expert::parse(text)?.agent)?;
        self.definitions.save_expert_text(id, text)
    }

    pub fn delete_expert(&self, id: &str) -> Result<()> {
        let users: Vec<String> = self
            .workflows()
            .into_iter()
            .filter(|w| workflow::references(&w.spec).0.contains(&id))
            .map(|w| w.spec.name)
            .collect();
        if !users.is_empty() {
            return Err(Error::Definition(format!(
                "{} uses this expert; change those steps first",
                users.join(", ")
            )));
        }
        self.definitions.delete_expert(id)
    }

    pub fn workflows(&self) -> Vec<Workflow> {
        self.definitions.workflows()
    }

    pub fn workflow(&self, id: &str) -> Result<Workflow> {
        self.definitions.workflow(id)
    }

    /// The workflow's experts and agents exist, and at most one step of a parallel step edits
    /// files, so a run can start it.
    pub fn check_workflow(&self, spec: &WorkflowSpec) -> Result<()> {
        workflow::validate(spec)?;
        let (experts, agents) = workflow::references(spec);
        let experts: HashMap<&str, Expert> = experts
            .into_iter()
            .map(|id| Ok((id, self.definitions.expert(id)?)))
            .collect::<Result<_>>()?;
        self.check_agents(agents)?;
        let edits_files = |step: &Step| match step {
            Step::Expert { expert, .. } => {
                experts[expert.as_str()].spec.permission != Permission::ReadOnly
            }
            _ => true,
        };
        for (i, step) in spec.steps.iter().enumerate() {
            if let Step::Parallel { steps, .. } = step {
                if steps.iter().filter(|s| edits_files(s)).count() > 1 {
                    return Err(Error::Definition(format!(
                        "step {}: at most one parallel step may edit files; a prompt step does, so make the others read-only experts",
                        i + 1
                    )));
                }
            }
        }
        Ok(())
    }

    pub fn save_workflow(&self, id: Option<&str>, spec: &WorkflowSpec) -> Result<Workflow> {
        self.check_workflow(spec)?;
        self.definitions.save_workflow(id, spec)
    }

    pub fn delete_workflow(&self, id: &str) -> Result<()> {
        let users: Vec<String> = self
            .jobs()?
            .into_iter()
            .filter(|j| j.spec.workflow.as_deref() == Some(id))
            .map(|j| j.spec.name)
            .collect();
        if !users.is_empty() {
            return Err(Error::Definition(format!(
                "the workflow is in use by the jobs {}; change or delete them first",
                users.join(", ")
            )));
        }
        self.definitions.delete_workflow(id)
    }

    /// Has the writer agent write or change an expert's SKILL.md, as git prompts do (ADR 0024).
    /// `current` is empty for a new expert.
    pub async fn draft_expert(
        &self,
        draft: &Draft<'_>,
        current: &str,
        writer: &Writer,
    ) -> Result<String> {
        let current = Part {
            name: "current",
            label: "Current file",
            text: current.to_owned(),
        };
        let text = self
            .draft(draft, current, EXPERT_ANSWER, writer, "SKILL.md", |t| {
                expert::parse(t).map(drop)
            })
            .await?;
        self.check_agent(&expert::parse(&text)?.agent)?;
        Ok(text)
    }

    /// Has the writer agent write or change a workflow; the editor shows it before it is saved.
    pub async fn draft_workflow(
        &self,
        draft: &Draft<'_>,
        current: Option<&WorkflowSpec>,
        writer: &Writer,
    ) -> Result<WorkflowSpec> {
        let current = Part {
            name: "current",
            label: "Current workflow",
            text: match current {
                Some(spec) => workflow::render(spec)?,
                None => "(empty: write a new workflow)".into(),
            },
        };
        let text = self
            .draft(draft, current, WORKFLOW_ANSWER, writer, "workflow", |t| {
                workflow::parse(t).map(drop)
            })
            .await?;
        workflow::parse(&text)
    }

    /// Runs the writer on the user's request with the agents and experts to pick from; returns its
    /// answer once `check` accepts it.
    async fn draft(
        &self,
        draft: &Draft<'_>,
        current: Part,
        answer_rule: &str,
        writer: &Writer,
        what: &str,
        check: impl Fn(&str) -> Result<()>,
    ) -> Result<String> {
        let agents = self.agent_settings()?.profiles;
        let list = |lines: Vec<String>| match lines.is_empty() {
            true => "(none)".to_owned(),
            false => lines.join("\n"),
        };
        let parts = [
            Part {
                name: "request",
                label: "The user asks",
                text: draft.request.to_owned(),
            },
            current,
            Part {
                name: "agents",
                label: "Agents",
                text: list(
                    agents
                        .iter()
                        .map(|a| format!("- {}: {}", a.id, a.name))
                        .collect(),
                ),
            },
            Part {
                name: "experts",
                label: "Experts",
                text: list(
                    self.experts()
                        .iter()
                        .map(|e| format!("- {}: {} ({})", e.id, e.spec.name, e.spec.description))
                        .collect(),
                ),
            },
        ];
        let prompt = crate::prompt::fill(draft.instructions, &parts, answer_rule);
        let (name, answer) = self.write_once(draft.worktree, writer, prompt).await?;
        let text = unfenced(&answer);
        check(&text).map_err(|e| {
            Error::Definition(format!("{name} didn't answer with a valid {what}: {e}"))
        })?;
        Ok(text)
    }
}

/// What the user asked the writer for, and where it runs.
pub struct Draft<'a> {
    pub worktree: &'a Path,
    /// The prompt template from the settings.
    pub instructions: &'a str,
    pub request: &'a str,
}

#[cfg(test)]
mod tests {
    use super::unfenced;

    #[test]
    fn answers_lose_their_code_fence() {
        assert_eq!(unfenced("```yaml\nname: a\n```\n"), "name: a\n");
        assert_eq!(unfenced("---\nname: a\n"), "---\nname: a\n");
    }
}
