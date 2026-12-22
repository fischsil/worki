use std::path::Path;

use super::ProjectService;
use crate::definitions::{
    expert, workflow, Definitions, Expert, ExpertSpec, Permission, Step, Workflow, WorkflowSpec,
};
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
        for id in experts {
            self.definitions.expert(id)?;
        }
        self.check_agents(agents)?;
        for (i, step) in spec.steps.iter().enumerate() {
            let Step::Parallel { steps, .. } = step else {
                continue;
            };
            let editors = steps.iter().filter(|s| self.edits_files(s)).count();
            if editors > 1 {
                return Err(Error::Definition(format!(
                    "step {}: at most one parallel step may edit files; make the others read-only experts",
                    i + 1
                )));
            }
        }
        Ok(())
    }

    fn edits_files(&self, step: &Step) -> bool {
        match step {
            Step::Expert { expert, .. } => self
                .definitions
                .expert(expert)
                .is_ok_and(|e| e.spec.permission != Permission::ReadOnly),
            _ => true,
        }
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
    pub async fn draft_expert(
        &self,
        worktree: &Path,
        prompt: &str,
        writer: &Writer,
    ) -> Result<String> {
        let (name, answer) = self
            .write_once(
                worktree,
                writer,
                crate::prompt::fill(prompt, &[], EXPERT_ANSWER),
            )
            .await?;
        let text = unfenced(&answer);
        let spec = expert::parse(&text).map_err(|e| {
            Error::Definition(format!("{name} didn't answer with a valid SKILL.md: {e}"))
        })?;
        self.check_agent(&spec.agent)?;
        Ok(text)
    }

    /// Has the writer agent write or change a workflow; the editor shows it before it is saved.
    pub async fn draft_workflow(
        &self,
        worktree: &Path,
        prompt: &str,
        writer: &Writer,
    ) -> Result<WorkflowSpec> {
        let (name, answer) = self
            .write_once(
                worktree,
                writer,
                crate::prompt::fill(prompt, &[], WORKFLOW_ANSWER),
            )
            .await?;
        workflow::parse(&unfenced(&answer)).map_err(|e| {
            Error::Definition(format!("{name} didn't answer with a valid workflow: {e}"))
        })
    }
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
