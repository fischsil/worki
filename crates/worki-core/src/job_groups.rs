//! One job for several projects: a job per project, linked by a group id (ADR 0024).

use crate::jobs::{validate, Job, JobSpec};
use crate::{Conversation, Error, ProjectService, Result};

impl ProjectService {
    /// Saves the job of `group` for each of `project_ids`: new projects get a job, and the jobs
    /// of projects no longer listed are deleted. Returns the conversations of the deleted jobs.
    pub fn save_job_group(
        &self,
        group: Option<&str>,
        project_ids: &[String],
        spec: JobSpec,
        enabled: bool,
    ) -> Result<(Vec<Job>, Vec<Conversation>)> {
        validate(&spec)?;
        if project_ids.is_empty() {
            return Err(Error::Job("pick at least one project".into()));
        }
        let members: Vec<Job> = match group {
            Some(group) => self
                .jobs()?
                .into_iter()
                .filter(|j| j.group_id == group)
                .collect(),
            None => Vec::new(),
        };
        let mut saved = Vec::new();
        for project_id in project_ids {
            let existing = members.iter().find(|j| &j.project_id == project_id);
            let mut job = self.save_job(
                existing.map(|j| j.id.as_str()),
                project_id,
                spec.clone(),
                enabled,
            )?;
            let group_id = group.map_or_else(
                || {
                    saved
                        .first()
                        .map_or(job.id.clone(), |j: &Job| j.group_id.clone())
                },
                str::to_owned,
            );
            if job.group_id != group_id {
                job.group_id = group_id;
                self.store.put_job(&job)?;
            }
            saved.push(job);
        }
        let mut conversations = Vec::new();
        for gone in members
            .iter()
            .filter(|j| !project_ids.contains(&j.project_id))
        {
            conversations.extend(self.delete_job(&gone.id)?);
        }
        Ok((saved, conversations))
    }
}
