//! What a job run's status is, from its session and how the agent's turns ended.

use worki_core::jobs::{short_message, JobRun, RunStatus};
use worki_pty::chat::TurnOutcome;
use worki_pty::{Activity, SessionInfo, SessionState};

use super::result::TaskResult;

const STOPPED: &str = "Stopped before it finished";
const NO_RESULT: &str = "The agent didn't report a result";

#[derive(Debug, PartialEq, Eq)]
pub struct Verdict {
    pub status: RunStatus,
    pub message: Option<String>,
    /// The user stopped the agent, so they know.
    by_user: bool,
}

impl Verdict {
    fn new(status: RunStatus, message: Option<String>) -> Self {
        Self {
            status,
            message: short_message(message),
            by_user: false,
        }
    }

    /// Whether the run no longer needs the user: a failure does until they open it, unless they
    /// caused it.
    pub fn seen(&self, was: bool) -> bool {
        match self.status {
            RunStatus::Failed => self.by_user,
            _ => was,
        }
    }
}

/// The status of an active run whose session is `session` (`None`: it was closed).
pub fn active(session: Option<&SessionInfo>) -> Verdict {
    let Some(s) = session else {
        return Verdict::new(RunStatus::Done, Some("The session was closed".into()));
    };
    match (&s.state, s.activity, &s.outcome) {
        (SessionState::Exited { code }, ..) if *code != 0 => Verdict::new(
            RunStatus::Failed,
            Some(format!("The agent exited with code {code}")),
        ),
        (SessionState::Exited { .. }, _, outcome) => finished(outcome.as_ref()),
        (SessionState::Running, Activity::Waiting, _) => {
            Verdict::new(RunStatus::Waiting, s.attention.clone())
        }
        (SessionState::Running, Activity::Idle, Some(outcome)) => finished(Some(outcome)),
        (SessionState::Running, ..) => Verdict::new(RunStatus::Running, None),
    }
}

/// How a run ends: by the last turn's error, else by the result the agent reported.
fn finished(outcome: Option<&TurnOutcome>) -> Verdict {
    match outcome {
        Some(o) if o.interrupted => Verdict {
            by_user: true,
            ..Verdict::new(RunStatus::Failed, Some(STOPPED.into()))
        },
        Some(o) if !o.ok => Verdict::new(RunStatus::Failed, o.error.clone()),
        Some(o) => reported(TaskResult::parse(&o.text)),
        None => reported(None),
    }
}

fn reported(result: Option<TaskResult>) -> Verdict {
    match result {
        Some(r) if r.success => Verdict::new(RunStatus::Done, r.summary),
        Some(r) => Verdict::new(
            RunStatus::Failed,
            r.summary
                .or_else(|| Some("The agent reported a failure".into())),
        ),
        None => Verdict::new(RunStatus::Done, Some(NO_RESULT.into())),
    }
}

/// What a new turn of a finished run's chat that the user went on with changes: a result line,
/// or an error while the run had already failed. `None` keeps the run as it is.
pub fn continued(run: &JobRun, outcome: &TurnOutcome) -> Option<Verdict> {
    if let Some(result) = TaskResult::parse(&outcome.text) {
        return Some(reported(Some(result)));
    }
    (!outcome.ok && !outcome.interrupted && run.status == RunStatus::Failed)
        .then(|| Verdict::new(RunStatus::Failed, outcome.error.clone()))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn outcome(error: Option<&str>, text: &str) -> TurnOutcome {
        TurnOutcome {
            ok: error.is_none(),
            interrupted: false,
            error: error.map(str::to_owned),
            text: text.into(),
        }
    }

    fn run(status: RunStatus) -> JobRun {
        JobRun {
            id: "r".into(),
            job_id: "j".into(),
            started_at: 0,
            finished_at: Some(1),
            status,
            message: None,
            session_id: Some("s".into()),
            worktree_path: None,
            seen: true,
        }
    }

    fn verdict(status: RunStatus, message: &str) -> Verdict {
        Verdict::new(status, Some(message.into()))
    }

    #[test]
    fn a_run_ends_as_its_agent_reports() {
        assert_eq!(
            finished(Some(&outcome(None, "Result: success — PR #1"))),
            verdict(RunStatus::Done, "PR #1")
        );
        assert_eq!(
            finished(Some(&outcome(None, "Result: failure — no network"))),
            verdict(RunStatus::Failed, "no network")
        );
        assert_eq!(
            finished(Some(&outcome(Some("overloaded"), "Result: success"))),
            verdict(RunStatus::Failed, "overloaded")
        );
        assert_eq!(
            finished(Some(&outcome(None, "All done."))),
            verdict(RunStatus::Done, NO_RESULT)
        );
        let stopped = finished(Some(&TurnOutcome {
            interrupted: true,
            ..outcome(None, "")
        }));
        assert_eq!(
            (stopped.status, stopped.seen(false)),
            (RunStatus::Failed, true)
        );
        assert!(!verdict(RunStatus::Failed, "x").seen(true));
        assert!(verdict(RunStatus::Done, "x").seen(true));
    }

    #[test]
    fn a_continued_run_changes_only_on_a_new_result_or_another_failure() {
        let done = run(RunStatus::Done);
        assert_eq!(continued(&done, &outcome(None, "Sure, here it is.")), None);
        assert_eq!(
            continued(&done, &outcome(None, "Result: failure — flaky")),
            Some(verdict(RunStatus::Failed, "flaky"))
        );
        assert_eq!(continued(&done, &outcome(Some("limit"), "")), None);
        let failed = run(RunStatus::Failed);
        assert_eq!(
            continued(&failed, &outcome(Some("limit"), "")),
            Some(verdict(RunStatus::Failed, "limit"))
        );
        assert_eq!(
            continued(&failed, &outcome(None, "Result: success — fixed")),
            Some(verdict(RunStatus::Done, "fixed"))
        );
    }
}
