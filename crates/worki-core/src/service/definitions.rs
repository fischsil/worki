use super::ProjectService;
use crate::definitions::{workflow, Definitions, Expert, ExpertSpec, Workflow, WorkflowSpec};
use crate::{Error, Result};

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

    /// The workflow's experts and agents exist, so a run can start it.
    pub fn check_workflow(&self, spec: &WorkflowSpec) -> Result<()> {
        workflow::validate(spec)?;
        let (experts, agents) = workflow::references(spec);
        for id in experts {
            self.definitions.expert(id)?;
        }
        self.check_agents(agents)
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
}
