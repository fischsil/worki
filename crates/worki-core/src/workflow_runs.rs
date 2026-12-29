//! Runs of a workflow: its steps run one after another in one worktree, the branches of a
//! parallel step at the same time (ADR 0024).

use std::path::{Path, PathBuf};

use rusqlite::{params, OptionalExtension, Row};
use serde::{Deserialize, Serialize};

use crate::definitions::{OnFailure, Step, Workflow};
use crate::jobs::{now, short_message, RunStatus, KEEP_RUNS, KEEP_RUN_SECS};
use crate::store::{json_column, Store};
use crate::Conversation;
use crate::{Error, ProjectService, Result};

/// What a run started from: the workflow as it was then, so changing the file doesn't change it.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct RunPlan {
    pub workflow_id: String,
    pub name: String,
    pub source: String,
    pub hash: String,
    pub steps: Vec<Step>,
    /// Given to every step.
    pub input: String,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct StepRun {
    /// 0-based, in the plan.
    pub step: usize,
    /// 0-based, in a parallel step; 0 for other steps.
    #[serde(default)]
    pub branch: usize,
    pub attempt: u32,
    pub session_id: Option<String>,
    pub profile_id: Option<String>,
    pub expert_hash: Option<String>,
    pub status: RunStatus,
    pub message: Option<String>,
    /// The agent's final message, for the later steps.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub output: Option<String>,
    pub started_at: i64,
    pub finished_at: Option<i64>,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct WorkflowRun {
    pub id: String,
    pub project_id: String,
    /// The job run this is, when a job started it.
    pub job_run_id: Option<String>,
    pub worktree_path: PathBuf,
    pub plan: RunPlan,
    pub status: RunStatus,
    pub message: Option<String>,
    pub steps: Vec<StepRun>,
    pub started_at: i64,
    pub finished_at: Option<i64>,
    pub seen: bool,
}

/// The step runs of each step started, in order: one for each branch of a parallel step.
fn groups(ran: &[StepRun]) -> impl DoubleEndedIterator<Item = &[StepRun]> {
    ran.chunk_by(|a, b| a.step == b.step && a.attempt == b.attempt)
}

/// The final messages of a step's step runs.
fn output(group: &[StepRun]) -> Option<String> {
    let outputs: Vec<&str> = group
        .iter()
        .filter_map(|r| r.output.as_deref().map(str::trim))
        .filter(|o| !o.is_empty())
        .collect();
    (!outputs.is_empty()).then(|| outputs.join("\n\n---\n\n"))
}

impl WorkflowRun {
    /// The step runs of the step that runs now, or ran last.
    pub fn current(&self) -> &[StepRun] {
        groups(&self.steps).next_back().unwrap_or_default()
    }

    pub fn current_mut(&mut self) -> &mut [StepRun] {
        let from = self.steps.len() - self.current().len();
        &mut self.steps[from..]
    }

    /// The step a step run runs: a branch of a parallel step, or the step itself.
    pub fn step_of(&self, ran: &StepRun) -> &Step {
        &self.plan.steps[ran.step].branches()[ran.branch]
    }

    /// The latest final messages of every step that ran before the current one, in the order they
    /// ended; a step that runs again gets its own earlier ones too.
    pub fn earlier_outputs(&self) -> Option<String> {
        let mut ran = groups(&self.steps);
        ran.next_back();
        let mut latest: Vec<&[StepRun]> = Vec::new();
        for group in ran {
            latest.retain(|g| g[0].step != group[0].step);
            latest.push(group);
        }
        let outputs: Vec<String> = latest
            .into_iter()
            .filter_map(|g| {
                let step = g[0].step;
                let label = self.plan.steps[step].label();
                let text = output(g)?;
                Some(format!(
                    "<step number=\"{}\" name=\"{label}\">\n{text}\n</step>",
                    step + 1
                ))
            })
            .collect();
        (!outputs.is_empty()).then(|| outputs.join("\n\n"))
    }

    /// The final messages of the last step that has any.
    pub fn last_output(&self) -> Option<String> {
        groups(&self.steps).rev().find_map(output)
    }

    /// Where the run is, such as "Step 2 of 5: reviewer".
    pub fn progress(&self) -> Option<String> {
        let at = self.current().first()?.step;
        let needs_user = match self.status {
            RunStatus::Waiting => " (needs you)",
            _ => "",
        };
        Some(format!(
            "Step {} of {}: {}{needs_user}",
            at + 1,
            self.plan.steps.len(),
            self.plan.steps[at].label()
        ))
    }

    pub fn step_conversations(&self) -> impl Iterator<Item = Conversation> + '_ {
        self.steps.iter().filter_map(|step| {
            Some(Conversation {
                session_id: step.session_id.clone()?,
                project_id: self.project_id.clone(),
                worktree: self.worktree_path.clone(),
                profile_id: step.profile_id.clone()?,
            })
        })
    }
}

#[derive(Debug, PartialEq, Eq)]
pub enum Next {
    Start { step: usize, attempt: u32 },
    Done,
    Fail(String),
}

fn failed(group: &[StepRun]) -> Option<&StepRun> {
    group.iter().find(|r| r.status == RunStatus::Failed)
}

/// What comes after the last step that ended; the first step when none ran yet. A parallel step
/// failed when one of its branches failed.
pub fn next(plan: &[Step], ran: &[StepRun]) -> Next {
    let Some(last) = groups(ran).next_back() else {
        return start(plan, ran, 0);
    };
    let at = last[0].step;
    let following = || match at + 1 {
        n if n >= plan.len() => Next::Done,
        n => start(plan, ran, n),
    };
    let Some(failure) = failed(last) else {
        return following();
    };
    let reason = failure
        .message
        .clone()
        .unwrap_or_else(|| "The step failed".into());
    match plan[at].on_failure() {
        OnFailure::Stop => Next::Fail(format!("Step {}: {reason}", at + 1)),
        OnFailure::Continue => following(),
        OnFailure::BackTo { step, max } => {
            let failures = groups(ran)
                .filter(|g| g[0].step == at && failed(g).is_some())
                .count();
            if failures as u32 > max {
                Next::Fail(format!(
                    "Step {} still failed after going back {max} times: {reason}",
                    at + 1
                ))
            } else {
                start(plan, ran, step - 1)
            }
        }
    }
}

fn start(plan: &[Step], ran: &[StepRun], step: usize) -> Next {
    if plan.is_empty() {
        return Next::Done;
    }
    let attempt = groups(ran).filter(|g| g[0].step == step).count() as u32 + 1;
    Next::Start { step, attempt }
}

const SELECT: &str = "SELECT id, project_id, job_run_id, worktree_path, plan, status, message, steps, started_at, finished_at, seen FROM workflow_runs";

fn json<T: serde::de::DeserializeOwned>(r: &Row, i: usize) -> rusqlite::Result<T> {
    json_column(r, i)?.ok_or(rusqlite::Error::InvalidColumnType(
        i,
        "json".into(),
        rusqlite::types::Type::Null,
    ))
}

fn row_to_run(r: &Row) -> rusqlite::Result<WorkflowRun> {
    Ok(WorkflowRun {
        id: r.get(0)?,
        project_id: r.get(1)?,
        job_run_id: r.get(2)?,
        worktree_path: PathBuf::from(r.get::<_, String>(3)?),
        plan: json(r, 4)?,
        status: RunStatus::parse(&r.get::<_, String>(5)?),
        message: r.get(6)?,
        steps: json(r, 7)?,
        started_at: r.get(8)?,
        finished_at: r.get(9)?,
        seen: r.get(10)?,
    })
}

impl Store {
    fn put_workflow_run(&self, run: &WorkflowRun) -> Result<()> {
        let conn = self.conn();
        conn.execute(
            "INSERT INTO workflow_runs (id, project_id, job_run_id, worktree_path, plan, status, message, steps, started_at, finished_at, seen, workflow_id)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12)
             ON CONFLICT(id) DO UPDATE SET status = excluded.status, message = excluded.message,
             steps = excluded.steps, finished_at = excluded.finished_at, seen = excluded.seen",
            params![
                run.id,
                run.project_id,
                run.job_run_id,
                run.worktree_path.to_string_lossy(),
                serde_json::to_string(&run.plan)?,
                run.status.as_str(),
                run.message,
                serde_json::to_string(&run.steps)?,
                run.started_at,
                run.finished_at,
                run.seen,
                run.plan.workflow_id,
            ],
        )?;
        Ok(())
    }

    pub(crate) fn workflow_runs_where(
        &self,
        filter: &str,
        args: impl rusqlite::Params,
    ) -> Result<Vec<WorkflowRun>> {
        self.query_all(
            &format!("{SELECT} {filter} ORDER BY started_at DESC, rowid DESC"),
            args,
            row_to_run,
        )
    }

    fn get_workflow_run(&self, id: &str) -> Result<WorkflowRun> {
        self.conn()
            .query_row(&format!("{SELECT} WHERE id = ?1"), [id], row_to_run)
            .optional()?
            .ok_or_else(|| Error::Job(format!("there is no workflow run {id}")))
    }

    /// Marks the run seen: by its id or by its job run's id.
    pub(crate) fn dismiss_workflow_run(&self, id: &str) -> Result<()> {
        self.conn().execute(
            "UPDATE workflow_runs SET seen = 1 WHERE id = ?1 OR job_run_id = ?1",
            [id],
        )?;
        Ok(())
    }

    fn prune_workflow_runs(&self, workflow_id: &str, keep: usize, since: i64) -> Result<()> {
        self.conn().execute(
            "DELETE FROM workflow_runs WHERE workflow_id = ?1
             AND status NOT IN ('running', 'waiting') AND (started_at < ?3 OR id NOT IN (
                SELECT id FROM workflow_runs WHERE workflow_id = ?1
                ORDER BY started_at DESC, rowid DESC LIMIT ?2))",
            params![workflow_id, keep, since],
        )?;
        Ok(())
    }
}

impl ProjectService {
    /// Records a run of `workflow` in `worktree`; the runner starts its first step.
    pub fn start_workflow_run(
        &self,
        project_id: &str,
        worktree: &Path,
        workflow: &Workflow,
        input: &str,
        job_run_id: Option<&str>,
    ) -> Result<WorkflowRun> {
        self.check_workflow(&workflow.spec)?;
        let run = WorkflowRun {
            id: uuid::Uuid::new_v4().to_string(),
            project_id: project_id.into(),
            job_run_id: job_run_id.map(str::to_owned),
            worktree_path: worktree.into(),
            plan: RunPlan {
                workflow_id: workflow.id.clone(),
                name: workflow.spec.name.clone(),
                source: workflow.source.clone(),
                hash: workflow.hash.clone(),
                steps: workflow.spec.steps.clone(),
                input: input.trim().into(),
            },
            status: RunStatus::Running,
            message: None,
            steps: Vec::new(),
            started_at: now(),
            finished_at: None,
            seen: false,
        };
        self.store.put_workflow_run(&run)?;
        self.store
            .prune_workflow_runs(&workflow.id, KEEP_RUNS, now() - KEEP_RUN_SECS)?;
        Ok(run)
    }

    pub fn workflow_run(&self, id: &str) -> Result<WorkflowRun> {
        self.store.get_workflow_run(id)
    }

    /// The latest runs, newest first, and older ones that are active or still need the user.
    pub fn workflow_runs(&self) -> Result<Vec<WorkflowRun>> {
        self.store.workflow_runs_where(
            "WHERE status IN ('running', 'waiting') OR (status = 'failed' AND seen = 0)
             OR id IN (SELECT id FROM workflow_runs ORDER BY started_at DESC LIMIT 50)",
            [],
        )
    }

    pub fn active_workflow_runs(&self) -> Result<Vec<WorkflowRun>> {
        self.store
            .workflow_runs_where("WHERE status IN ('running', 'waiting')", [])
    }

    pub fn workflow_runs_in(&self, worktree: &Path) -> Result<Vec<WorkflowRun>> {
        self.store
            .workflow_runs_where("WHERE worktree_path = ?1", [worktree.to_string_lossy()])
    }

    pub fn workflow_run_of_job_run(&self, job_run_id: &str) -> Result<Option<WorkflowRun>> {
        Ok(self
            .store
            .workflow_runs_where("WHERE job_run_id = ?1", [job_run_id])?
            .into_iter()
            .next())
    }

    pub fn update_workflow_run(&self, mut run: WorkflowRun) -> Result<WorkflowRun> {
        if !run.status.is_active() && run.finished_at.is_none() {
            run.finished_at = Some(now());
        }
        run.message = short_message(run.message);
        for step in &mut run.steps {
            step.message = short_message(step.message.take());
            if !step.status.is_active() && step.finished_at.is_none() {
                step.finished_at = Some(now());
            }
        }
        self.store.put_workflow_run(&run)?;
        Ok(run)
    }

    pub fn dismiss_workflow_run(&self, id: &str) -> Result<()> {
        self.store.dismiss_workflow_run(id)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::definitions::Step;

    fn expert(on_failure: OnFailure) -> Step {
        Step::Expert {
            expert: "e".into(),
            input: String::new(),
            on_failure,
        }
    }

    fn ran(step: usize, status: RunStatus) -> StepRun {
        StepRun {
            step,
            branch: 0,
            attempt: 1,
            session_id: None,
            profile_id: None,
            expert_hash: None,
            status,
            message: Some("why".into()),
            output: None,
            started_at: 0,
            finished_at: None,
        }
    }

    use RunStatus::{Done, Failed};

    fn go(step: usize, attempt: u32) -> Next {
        Next::Start { step, attempt }
    }

    #[test]
    fn steps_run_in_order_until_the_last() {
        let plan = [expert(OnFailure::Stop), Step::WaitForMe];
        assert_eq!(next(&plan, &[]), go(0, 1));
        assert_eq!(next(&plan, &[ran(0, Done)]), go(1, 1));
        assert_eq!(next(&plan, &[ran(0, Done), ran(1, Done)]), Next::Done);
        assert_eq!(next(&[], &[]), Next::Done);
    }

    #[test]
    fn a_failure_stops_or_continues() {
        let plan = [expert(OnFailure::Stop), expert(OnFailure::Continue)];
        assert_eq!(
            next(&plan, &[ran(0, Failed)]),
            Next::Fail("Step 1: why".into())
        );
        assert_eq!(next(&plan, &[ran(0, Done), ran(1, Failed)]), Next::Done);
        let plan = [expert(OnFailure::Continue), expert(OnFailure::Stop)];
        assert_eq!(next(&plan, &[ran(0, Failed)]), go(1, 1));
    }

    #[test]
    fn going_back_stops_after_max() {
        let plan = [
            expert(OnFailure::Stop),
            expert(OnFailure::BackTo { step: 1, max: 2 }),
        ];
        let mut history = vec![ran(0, Done), ran(1, Failed)];
        assert_eq!(next(&plan, &history), go(0, 2));
        history.extend([ran(0, Done), ran(1, Failed)]);
        assert_eq!(next(&plan, &history), go(0, 3));
        history.extend([ran(0, Done), ran(1, Failed)]);
        assert!(
            matches!(next(&plan, &history), Next::Fail(m) if m.contains("after going back 2 times"))
        );
    }

    #[test]
    fn a_parallel_step_fails_when_a_branch_fails() {
        let parallel = Step::Parallel {
            steps: vec![expert(OnFailure::Stop), expert(OnFailure::Stop)],
            on_failure: OnFailure::BackTo { step: 1, max: 1 },
        };
        let plan = [expert(OnFailure::Stop), parallel];
        let branch = |b, status| StepRun {
            branch: b,
            ..ran(1, status)
        };
        let mut history = vec![ran(0, Done), branch(0, Done), branch(1, Done)];
        assert_eq!(next(&plan, &history), Next::Done);
        history[2].status = Failed;
        assert_eq!(next(&plan, &history), go(0, 2));
        let run = WorkflowRun {
            steps: history.clone(),
            ..stored_run()
        };
        assert_eq!(run.current().len(), 2);
        history.extend([ran(0, Done), branch(0, Failed), branch(1, Done)]);
        assert!(matches!(next(&plan, &history), Next::Fail(_)));
    }

    fn said(step: usize, branch: usize, attempt: u32, text: &str) -> StepRun {
        StepRun {
            branch,
            attempt,
            output: Some(text.into()),
            ..ran(step, Done)
        }
    }

    #[test]
    fn a_step_gets_the_final_messages_of_every_earlier_step() {
        let mut run = stored_run();
        run.plan.steps = vec![
            expert(OnFailure::Stop),
            Step::Parallel {
                steps: vec![expert(OnFailure::Stop), expert(OnFailure::Stop)],
                on_failure: OnFailure::Stop,
            },
            Step::WaitForMe,
            expert(OnFailure::Stop),
        ];
        run.steps = vec![ran(0, RunStatus::Running)];
        assert_eq!(run.earlier_outputs(), None);
        run.steps = vec![
            said(0, 0, 1, "plan"),
            said(1, 0, 1, "a"),
            said(1, 1, 1, "b"),
            ran(2, Done),
            ran(3, RunStatus::Running),
        ];
        assert_eq!(
            run.earlier_outputs().as_deref(),
            Some("<step number=\"1\" name=\"e\">\nplan\n</step>\n\n<step number=\"2\" name=\"e and e in parallel\">\na\n\n---\n\nb\n</step>")
        );
        assert_eq!(run.last_output().as_deref(), Some("a\n\n---\n\nb"));
    }

    #[test]
    fn a_step_that_runs_again_gets_its_own_message_and_only_the_latest_of_each_step() {
        let mut run = stored_run();
        run.plan.steps = vec![expert(OnFailure::Stop), expert(OnFailure::Stop)];
        run.steps = vec![
            said(0, 0, 1, "plan 1"),
            said(1, 0, 1, "review 1"),
            said(0, 0, 2, "plan 2"),
            said(1, 0, 2, "review 2"),
            StepRun {
                attempt: 3,
                ..ran(0, RunStatus::Running)
            },
        ];
        assert_eq!(
            run.earlier_outputs().as_deref(),
            Some("<step number=\"1\" name=\"e\">\nplan 2\n</step>\n\n<step number=\"2\" name=\"e\">\nreview 2\n</step>")
        );
    }

    #[test]
    fn progress_names_the_current_step_and_whether_it_needs_the_user() {
        let mut run = WorkflowRun {
            status: RunStatus::Waiting,
            ..stored_run()
        };
        assert_eq!(
            run.progress().as_deref(),
            Some("Step 1 of 1: wait for the user's OK (needs you)")
        );
        run.steps.clear();
        assert_eq!(run.progress(), None);
    }

    fn stored_run() -> WorkflowRun {
        WorkflowRun {
            id: "w".into(),
            project_id: "p".into(),
            job_run_id: None,
            worktree_path: "/r".into(),
            plan: RunPlan {
                workflow_id: "ship".into(),
                name: "Ship".into(),
                source: "personal".into(),
                hash: "h".into(),
                steps: vec![Step::WaitForMe],
                input: String::new(),
            },
            status: RunStatus::Running,
            message: None,
            steps: vec![ran(0, RunStatus::Waiting)],
            started_at: 1,
            finished_at: None,
            seen: false,
        }
    }

    #[test]
    fn runs_are_stored() {
        let store = Store::in_memory().unwrap();
        store
            .insert_project(&crate::store::tests::project("p", "/r"))
            .unwrap();
        let mut run = stored_run();
        store.put_workflow_run(&run).unwrap();
        run.status = RunStatus::Done;
        store.put_workflow_run(&run).unwrap();
        assert_eq!(store.get_workflow_run("w").unwrap(), run);
        store.prune_workflow_runs("ship", 0, 10).unwrap();
        assert!(store.get_workflow_run("w").is_err());
    }

    #[test]
    fn a_workflow_jobs_run_shows_its_workflow_run() {
        let service = crate::jobs::tests::service_with_job();
        let job_run = service.add_job_run("j", RunStatus::Running, None).unwrap();
        let mut run = WorkflowRun {
            job_run_id: Some(job_run.id.clone()),
            ..stored_run()
        };
        service.store.put_workflow_run(&run).unwrap();
        run.status = RunStatus::Failed;
        run.message = Some("Step 1: why".into());
        run.finished_at = Some(5);
        service.store.put_workflow_run(&run).unwrap();

        let shown = service.job_runs("j").unwrap().remove(0);
        assert_eq!(shown.status, RunStatus::Failed);
        assert_eq!(shown.message.as_deref(), Some("Step 1: why"));
        assert_eq!(shown.worktree_path.as_deref(), Some(Path::new("/r")));
        assert!(service.active_job_runs().unwrap().is_empty());
        service.store.dismiss_workflow_run(&job_run.id).unwrap();
        assert!(service.job_runs("j").unwrap()[0].seen);
    }
}
