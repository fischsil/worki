use std::collections::HashMap;
use std::path::{Path, PathBuf};

use chrono::{Datelike, Duration, Local, NaiveTime, TimeZone};
use serde::{Deserialize, Serialize};

use crate::{
    Conversation, Error, Isolation, ProjectIsolation, ProjectKind, ProjectService, Result,
};

/// A run due longer ago than this counts as missed while worki was closed.
const GRACE_SECS: i64 = 5 * 60;
const RECENT_RUNS: usize = 5;
pub(crate) const KEEP_RUNS: usize = 200;
pub(crate) const KEEP_RUN_SECS: i64 = 90 * 24 * 60 * 60;
const MIN_INTERVAL_MINUTES: u32 = 1;
const MAX_MESSAGE_CHARS: usize = 300;

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(
    tag = "kind",
    rename_all = "camelCase",
    rename_all_fields = "camelCase"
)]
pub enum Schedule {
    Interval {
        minutes: u32,
    },
    /// At `at` (`HH:MM`, local time) on the given weekdays, 0 = Monday.
    Days {
        days: Vec<u8>,
        at: String,
    },
}

/// Where a run of a job in a git project works. Folder projects have only one place.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(
    tag = "kind",
    rename_all = "camelCase",
    rename_all_fields = "camelCase"
)]
pub enum Place {
    /// A new worktree per run, from `base` (the project's default base when unset).
    Fresh {
        base: Option<String>,
    },
    /// One worktree that belongs to the job and is reused by every run.
    Same,
    Main,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct JobSpec {
    pub name: String,
    #[serde(default)]
    pub prompt: String,
    #[serde(default)]
    pub profile_id: String,
    /// The id of the workflow the job runs, in place of a prompt and an agent (ADR 0024).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub workflow: Option<String>,
    #[serde(default)]
    pub model: Option<String>,
    #[serde(default)]
    pub effort: Option<String>,
    #[serde(default)]
    pub permission_mode: Option<String>,
    pub schedule: Schedule,
    pub place: Place,
    /// For the worktrees the job creates; the main checkout and a folder keep their own.
    #[serde(default)]
    pub isolation: ProjectIsolation,
    #[serde(default = "yes")]
    pub catch_up: bool,
    /// Each run goes on with the last run's conversation instead of starting a new one.
    #[serde(default)]
    pub reuse_session: bool,
}

fn yes() -> bool {
    true
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct Job {
    pub id: String,
    /// One job for several projects is a job per project with the same group, the first one's
    /// id (ADR 0024). A job on its own is its own group.
    pub group_id: String,
    /// Unique in its project and kept when the job is renamed; names the job's branches.
    pub key: String,
    pub project_id: String,
    #[serde(flatten)]
    pub spec: JobSpec,
    pub enabled: bool,
    pub next_run_at: Option<i64>,
    /// The job's own worktree, for [`Place::Same`], once a run created it.
    pub worktree_path: Option<PathBuf>,
    pub created_at: i64,
}

#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub enum RunStatus {
    Running,
    Waiting,
    Done,
    Failed,
    Skipped,
}

impl RunStatus {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Running => "running",
            Self::Waiting => "waiting",
            Self::Done => "done",
            Self::Failed => "failed",
            Self::Skipped => "skipped",
        }
    }

    pub fn parse(s: &str) -> Self {
        match s {
            "running" => Self::Running,
            "waiting" => Self::Waiting,
            "done" => Self::Done,
            "skipped" => Self::Skipped,
            _ => Self::Failed,
        }
    }

    pub fn is_active(self) -> bool {
        matches!(self, Self::Running | Self::Waiting)
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct JobRun {
    pub id: String,
    pub job_id: String,
    pub started_at: i64,
    pub finished_at: Option<i64>,
    pub status: RunStatus,
    pub message: Option<String>,
    pub session_id: Option<String>,
    pub worktree_path: Option<PathBuf>,
    /// The user opened or dismissed it, so it no longer needs them.
    pub seen: bool,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct JobOverview {
    #[serde(flatten)]
    pub job: Job,
    /// The latest runs, newest first, then older runs that still need the user.
    pub runs: Vec<JobRun>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Due {
    Run,
    /// Due while worki was closed, and the job doesn't catch up.
    Missed,
}

fn run_conversation(job: &Job, run: JobRun) -> Option<Conversation> {
    Some(Conversation {
        session_id: run.session_id?,
        project_id: job.project_id.clone(),
        worktree: run.worktree_path?,
        profile_id: job.spec.profile_id.clone(),
    })
}

/// One conversation per session: runs of a job that reuses its session share one.
fn distinct(mut conversations: Vec<Conversation>) -> Vec<Conversation> {
    let mut seen = std::collections::HashSet::new();
    conversations.retain(|c| seen.insert(c.session_id.clone()));
    conversations
}

/// A run's message as it is stored: at most [`MAX_MESSAGE_CHARS`], cut at a word, with "…".
pub fn short_message(message: Option<String>) -> Option<String> {
    let message = message?;
    let message = message.trim();
    if message.chars().count() <= MAX_MESSAGE_CHARS {
        return Some(message.to_owned());
    }
    let (end, _) = message
        .char_indices()
        .nth(MAX_MESSAGE_CHARS - 1)
        .expect("longer than the limit");
    let cut = &message[..end];
    let cut = cut
        .rfind(char::is_whitespace)
        .map_or(cut, |space| &cut[..space]);
    Some(format!("{}…", cut.trim_end()))
}

pub fn now() -> i64 {
    Local::now().timestamp()
}

/// Names a run's fresh worktree: month, day and local time to the second.
pub fn run_stamp() -> String {
    Local::now().format("%m%d-%H%M%S").to_string()
}

/// Every branch a job's runs create starts with this, so its worktrees can be found by branch.
pub fn branch_prefix(job: &Job) -> String {
    format!("job/{}/", job.key)
}

/// The job name as a branch-safe key, numbered when another job of the project has it.
pub(crate) fn unique_key(name: &str, taken: &[String]) -> String {
    let base = crate::paths::slug(name);
    std::iter::once(base.clone())
        .chain((2..).map(|n| format!("{base}-{n}")))
        .find(|key| !taken.contains(key))
        .expect("an unused number")
}

pub fn validate(spec: &JobSpec) -> Result<()> {
    let invalid = |m: &str| Err(Error::Job(m.into()));
    if spec.name.trim().is_empty() {
        return invalid("give the job a name");
    }
    match &spec.workflow {
        Some(id) if id.trim().is_empty() => return invalid("pick a workflow"),
        Some(_) if spec.reuse_session => {
            return invalid("a workflow job starts new chats; it can't go on with the last one")
        }
        Some(_) if spec.permission_mode.is_some() => {
            return invalid("a workflow's steps take their permissions from their agents")
        }
        Some(_) => {}
        None if spec.prompt.trim().is_empty() => return invalid("write what the agent should do"),
        None if spec.profile_id.trim().is_empty() => return invalid("pick an agent"),
        None => {}
    }
    match &spec.schedule {
        Schedule::Interval { minutes } if *minutes < MIN_INTERVAL_MINUTES => {
            invalid("run a job at most every minute")
        }
        Schedule::Days { days, .. } if days.is_empty() || days.iter().any(|d| *d > 6) => {
            invalid("pick at least one day")
        }
        Schedule::Days { at, .. } if parse_time(at).is_none() => invalid("enter the time as HH:MM"),
        _ => Ok(()),
    }
}

fn parse_time(at: &str) -> Option<NaiveTime> {
    NaiveTime::parse_from_str(at.trim(), "%H:%M").ok()
}

/// The first run time strictly after `after`, in local time.
pub fn next_run(schedule: &Schedule, after: i64) -> Option<i64> {
    next_run_in(schedule, after, &Local)
}

fn next_run_in<Tz: TimeZone>(schedule: &Schedule, after: i64, tz: &Tz) -> Option<i64> {
    match schedule {
        Schedule::Interval { minutes } => Some(after + i64::from(*minutes) * 60),
        Schedule::Days { days, at } => {
            let time = parse_time(at)?;
            let start = tz.timestamp_opt(after, 0).single()?.date_naive();
            (0..=7).find_map(|offset| {
                let date = start + Duration::days(offset);
                let weekday = date.weekday().num_days_from_monday() as u8;
                if !days.contains(&weekday) {
                    return None;
                }
                let local = date.and_time(time);
                // A time that a clock change skips runs an hour later.
                let at = tz
                    .from_local_datetime(&local)
                    .earliest()
                    .or_else(|| {
                        tz.from_local_datetime(&(local + Duration::hours(1)))
                            .earliest()
                    })?
                    .timestamp();
                (at > after).then_some(at)
            })
        }
    }
}

pub fn due(job: &Job, now: i64) -> Option<Due> {
    let next = job.next_run_at.filter(|_| job.enabled)?;
    if next > now {
        None
    } else if now - next > GRACE_SECS && !job.spec.catch_up {
        Some(Due::Missed)
    } else {
        Some(Due::Run)
    }
}

impl ProjectService {
    pub fn jobs(&self) -> Result<Vec<Job>> {
        self.store.list_jobs()
    }

    pub fn job(&self, id: &str) -> Result<Job> {
        self.store.get_job(id)
    }

    pub fn job_overview(&self) -> Result<Vec<JobOverview>> {
        self.jobs()?
            .into_iter()
            .map(|job| {
                let mut runs = self.store.job_runs(&job.id, RECENT_RUNS)?;
                for run in self.store.runs_needing_user(&job.id)? {
                    if !runs.iter().any(|r| r.id == run.id) {
                        runs.push(run);
                    }
                }
                Ok(JobOverview { job, runs })
            })
            .collect()
    }

    /// The job's latest finished run that has a session.
    pub fn last_session_run(&self, job_id: &str) -> Result<Option<JobRun>> {
        self.store.last_session_run(job_id)
    }

    /// Creates a job when `id` is `None`, else changes it; either way it is next due from now. A
    /// new job joins `group`, or is its own group without one.
    pub fn save_job(
        &self,
        id: Option<&str>,
        group: Option<&str>,
        project_id: &str,
        spec: JobSpec,
        enabled: bool,
    ) -> Result<Job> {
        validate(&spec)?;
        let project = self.project(project_id)?;
        if project.kind == ProjectKind::Git
            && spec.reuse_session
            && matches!(spec.place, Place::Fresh { .. })
        {
            return Err(Error::Job(
                "a fresh worktree has no last session; pick the same worktree or the main checkout"
                    .into(),
            ));
        }
        if project.kind == ProjectKind::Git && spec.place == Place::Main {
            let isolation = self.isolation_for_worktree(&project, &project.repo_path)?;
            if matches!(isolation, Isolation::MacUser { .. }) {
                return Err(Error::Job(
                    "User Isolation can't work in the main checkout; pick a worktree or another isolation".into(),
                ));
            }
        }
        let next_run_at = enabled.then(|| next_run(&spec.schedule, now())).flatten();
        let taken: Vec<String> = self
            .jobs()?
            .into_iter()
            .filter(|j| j.project_id == project_id && Some(j.id.as_str()) != id)
            .map(|j| j.key)
            .collect();
        let job = match id {
            Some(id) => {
                let old = self.job(id)?;
                let worktree_path = old.worktree_path.filter(|_| old.project_id == project_id);
                let key = if taken.contains(&old.key) {
                    unique_key(&spec.name, &taken)
                } else {
                    old.key
                };
                Job {
                    key,
                    project_id: project_id.into(),
                    spec,
                    enabled,
                    next_run_at,
                    worktree_path,
                    ..old
                }
            }
            None => {
                let id = uuid::Uuid::new_v4().to_string();
                Job {
                    group_id: group.map_or_else(|| id.clone(), str::to_owned),
                    id,
                    key: unique_key(&spec.name, &taken),
                    project_id: project_id.into(),
                    spec,
                    enabled,
                    next_run_at,
                    worktree_path: None,
                    created_at: now(),
                }
            }
        };
        self.store.put_job(&job)?;
        Ok(job)
    }

    pub fn delete_job(&self, id: &str) -> Result<Vec<Conversation>> {
        let job = self.job(id)?;
        let mut conversations: Vec<Conversation> = self
            .store
            .job_runs_with_sessions(id)?
            .into_iter()
            .filter_map(|run| run_conversation(&job, run))
            .collect();
        for run in self.store.workflow_runs_where(
            "WHERE job_run_id IN (SELECT id FROM job_runs WHERE job_id = ?1)",
            [id],
        )? {
            conversations.extend(run.step_conversations());
        }
        let conversations = distinct(conversations);
        self.store.delete_job(id)?;
        Ok(conversations)
    }

    /// The conversations saved to reopen at start, or started by a job run, in `worktree`.
    pub fn conversations_in(&self, worktree: &Path) -> Result<Vec<Conversation>> {
        let mut conversations: Vec<Conversation> = self
            .saved_sessions()?
            .into_iter()
            .filter(|s| s.worktree_path == worktree)
            .map(Conversation::from)
            .collect();
        let mut jobs = HashMap::new();
        for run in self.store.job_runs_in(worktree)? {
            if !jobs.contains_key(&run.job_id) {
                jobs.insert(run.job_id.clone(), self.job(&run.job_id)?);
            }
            conversations.extend(run_conversation(&jobs[&run.job_id], run));
        }
        for run in self.workflow_runs_in(worktree)? {
            conversations.extend(run.step_conversations());
        }
        Ok(distinct(conversations))
    }

    pub fn set_job_enabled(&self, id: &str, enabled: bool) -> Result<Job> {
        let job = self.job(id)?;
        self.save_job(Some(id), None, &job.project_id.clone(), job.spec, enabled)
    }

    /// Jobs due at `now`, each moved on to its next run so it is not due twice.
    pub fn take_due_jobs(&self, now: i64) -> Result<Vec<(Job, Due)>> {
        let mut taken = Vec::new();
        for mut job in self.store.due_jobs(now)? {
            if let Some(due) = due(&job, now) {
                job.next_run_at = next_run(&job.spec.schedule, now);
                self.store.put_job(&job)?;
                taken.push((job, due));
            }
        }
        Ok(taken)
    }

    pub fn set_job_worktree(&self, id: &str, path: PathBuf) -> Result<()> {
        let job = self.job(id)?;
        self.store.put_job(&Job {
            worktree_path: Some(path),
            ..job
        })
    }

    pub fn add_job_run(
        &self,
        job_id: &str,
        status: RunStatus,
        message: Option<String>,
    ) -> Result<JobRun> {
        let at = now();
        let run = JobRun {
            id: uuid::Uuid::new_v4().to_string(),
            job_id: job_id.into(),
            started_at: at,
            finished_at: (!status.is_active()).then_some(at),
            status,
            message: short_message(message),
            session_id: None,
            worktree_path: None,
            seen: false,
        };
        self.store.put_job_run(&run)?;
        self.store
            .prune_job_runs(job_id, KEEP_RUNS, at - KEEP_RUN_SECS)?;
        Ok(run)
    }

    pub fn job_run(&self, id: &str) -> Result<JobRun> {
        self.store.get_job_run(id)
    }

    pub fn job_runs(&self, job_id: &str) -> Result<Vec<JobRun>> {
        self.store.job_runs(job_id, KEEP_RUNS)
    }

    pub fn job_run_by_session(&self, session_id: &str) -> Result<Option<JobRun>> {
        self.store.job_run_by_session(session_id)
    }

    pub fn active_job_runs(&self) -> Result<Vec<JobRun>> {
        self.store.active_job_runs()
    }

    /// Active runs that are a chat; a workflow job's runs follow their workflow run instead.
    pub fn active_chat_job_runs(&self) -> Result<Vec<JobRun>> {
        self.store.active_chat_job_runs()
    }

    pub fn update_job_run(&self, mut run: JobRun) -> Result<JobRun> {
        if !run.status.is_active() && run.finished_at.is_none() {
            run.finished_at = Some(now());
        }
        run.message = short_message(run.message);
        self.store.put_job_run(&run)?;
        Ok(run)
    }

    pub fn dismiss_job_run(&self, id: &str) -> Result<()> {
        self.store.dismiss_workflow_run(id)?;
        let run = self.job_run(id)?;
        self.store.put_job_run(&JobRun { seen: true, ..run })
    }
}

#[cfg(test)]
pub(crate) mod tests {
    use chrono::{FixedOffset, NaiveDate, Utc};

    use super::*;

    fn at(y: i32, m: u32, d: u32, h: u32, min: u32) -> i64 {
        NaiveDate::from_ymd_opt(y, m, d)
            .unwrap()
            .and_hms_opt(h, min, 0)
            .unwrap()
            .and_utc()
            .timestamp()
    }

    fn days(days: &[u8], at: &str) -> Schedule {
        Schedule::Days {
            days: days.to_vec(),
            at: at.into(),
        }
    }

    fn job(next: Option<i64>, catch_up: bool) -> Job {
        Job {
            group_id: "j".into(),
            id: "j".into(),
            key: "n".into(),
            project_id: "p".into(),
            spec: JobSpec {
                name: "n".into(),
                prompt: "p".into(),
                profile_id: "claude".into(),
                workflow: None,
                model: None,
                effort: None,
                permission_mode: None,
                schedule: Schedule::Interval { minutes: 60 },
                place: Place::Fresh { base: None },
                isolation: ProjectIsolation::Inherit,
                catch_up,
                reuse_session: false,
            },
            enabled: true,
            next_run_at: next,
            worktree_path: None,
            created_at: 0,
        }
    }

    #[test]
    fn a_job_runs_a_prompt_or_a_workflow() {
        let prompt = job(None, false).spec;
        assert!(validate(&prompt).is_ok());
        let workflow = JobSpec {
            prompt: String::new(),
            profile_id: String::new(),
            workflow: Some("ship".into()),
            ..prompt.clone()
        };
        assert!(validate(&workflow).is_ok());
        assert!(validate(&JobSpec {
            reuse_session: true,
            ..workflow
        })
        .is_err());
        assert!(validate(&JobSpec {
            prompt: " ".into(),
            ..prompt
        })
        .is_err());
    }

    #[test]
    fn long_messages_are_cut_at_a_word() {
        assert_eq!(short_message(Some(" ok ".into())).as_deref(), Some("ok"));
        let long = "word ".repeat(100);
        let short = short_message(Some(long)).unwrap();
        assert!(short.chars().count() <= MAX_MESSAGE_CHARS);
        assert!(short.ends_with("word…"), "{short}");
        let unbroken = "é".repeat(400);
        assert_eq!(
            short_message(Some(unbroken)).unwrap().chars().count(),
            MAX_MESSAGE_CHARS
        );
    }

    #[test]
    fn intervals_count_from_the_last_run() {
        let s = Schedule::Interval { minutes: 90 };
        assert_eq!(next_run_in(&s, 1_000, &Utc), Some(1_000 + 5_400));
    }

    #[test]
    fn days_run_later_today_or_on_the_next_listed_day() {
        // 2026-12-16 is a Wednesday (2).
        let weekdays = days(&[0, 1, 2, 3, 4], "08:30");
        assert_eq!(
            next_run_in(&weekdays, at(2026, 12, 16, 7, 0), &Utc),
            Some(at(2026, 12, 16, 8, 30))
        );
        assert_eq!(
            next_run_in(&weekdays, at(2026, 12, 16, 8, 30), &Utc),
            Some(at(2026, 12, 17, 8, 30))
        );
        assert_eq!(
            next_run_in(&weekdays, at(2026, 12, 18, 9, 0), &Utc),
            Some(at(2026, 12, 21, 8, 30))
        );
        let fridays = days(&[4], "16:00");
        assert_eq!(
            next_run_in(&fridays, at(2026, 12, 18, 16, 0), &Utc),
            Some(at(2026, 12, 25, 16, 0))
        );
    }

    #[test]
    fn days_use_the_local_clock() {
        let zurich = FixedOffset::east_opt(3600).unwrap();
        assert_eq!(
            next_run_in(&days(&[2], "08:30"), at(2026, 12, 16, 0, 0), &zurich),
            Some(at(2026, 12, 16, 7, 30))
        );
    }

    #[test]
    fn invalid_schedules_are_refused() {
        let mut spec = job(None, true).spec;
        spec.schedule = Schedule::Interval { minutes: 0 };
        assert!(validate(&spec).is_err());
        spec.schedule = days(&[], "08:00");
        assert!(validate(&spec).is_err());
        spec.schedule = days(&[1], "25:00");
        assert!(validate(&spec).is_err());
        spec.schedule = days(&[1], "08:00");
        assert!(validate(&spec).is_ok());
    }

    #[test]
    fn late_runs_catch_up_only_when_the_job_says_so() {
        assert_eq!(due(&job(Some(100), true), 50), None);
        assert_eq!(
            due(&job(Some(100), false), 100 + GRACE_SECS),
            Some(Due::Run)
        );
        assert_eq!(due(&job(Some(100), true), 100_000), Some(Due::Run));
        assert_eq!(due(&job(Some(100), false), 100_000), Some(Due::Missed));
        let mut paused = job(Some(100), true);
        paused.enabled = false;
        assert_eq!(due(&paused, 100_000), None);
    }

    fn run(i: i64, status: RunStatus, seen: bool) -> JobRun {
        JobRun {
            id: i.to_string(),
            job_id: "j".into(),
            started_at: i,
            finished_at: None,
            status,
            message: None,
            session_id: Some(format!("s{i}")),
            worktree_path: None,
            seen,
        }
    }

    pub(crate) fn service_with_job() -> ProjectService {
        let service = ProjectService::new(crate::store::Store::in_memory().unwrap());
        service
            .store
            .insert_project(&crate::store::tests::project("p", "/repo"))
            .unwrap();
        service.store.put_job(&job(Some(5), true)).unwrap();
        service
    }

    #[test]
    fn the_overview_keeps_older_runs_that_need_the_user() {
        let service = service_with_job();
        service
            .store
            .put_job_run(&run(1, RunStatus::Failed, false))
            .unwrap();
        service
            .store
            .put_job_run(&run(2, RunStatus::Failed, true))
            .unwrap();
        for i in 3..=9 {
            service
                .store
                .put_job_run(&run(i, RunStatus::Done, false))
                .unwrap();
        }
        let runs = &service.job_overview().unwrap()[0].runs;
        let ids: Vec<_> = runs.iter().map(|r| r.id.as_str()).collect();
        assert_eq!(ids, ["9", "8", "7", "6", "5", "1"]);
        assert_eq!(
            service
                .last_session_run("j")
                .unwrap()
                .and_then(|r| r.session_id)
                .as_deref(),
            Some("s9")
        );
    }

    #[test]
    fn only_enabled_jobs_whose_time_has_come_are_due() {
        let service = service_with_job();
        assert!(service.store.due_jobs(4).unwrap().is_empty());
        assert_eq!(service.store.due_jobs(5).unwrap().len(), 1);
        service.set_job_enabled("j", false).unwrap();
        assert!(service.store.due_jobs(5).unwrap().is_empty());
    }

    #[test]
    fn only_jobs_whose_runs_share_a_place_reuse_the_session() {
        let service = service_with_job();
        let mut folder = crate::store::tests::project("f", "/folder");
        folder.kind = ProjectKind::Folder;
        service.store.insert_project(&folder).unwrap();
        let spec = JobSpec {
            reuse_session: true,
            ..job(None, true).spec
        };
        assert!(service
            .save_job(None, None, "p", spec.clone(), true)
            .is_err());
        assert!(service
            .save_job(None, None, "f", spec.clone(), true)
            .is_ok());
        let same = JobSpec {
            place: Place::Same,
            ..spec
        };
        assert!(service.save_job(None, None, "p", same, true).is_ok());
    }

    #[test]
    fn a_job_group_has_a_job_per_project() {
        let service = service_with_job();
        let mut folder = crate::store::tests::project("f", "/folder");
        folder.kind = ProjectKind::Folder;
        service.store.insert_project(&folder).unwrap();
        let spec = job(None, true).spec;
        let both = ["p".to_string(), "f".to_string()];
        let (saved, _) = service
            .save_job_group(Some("j"), &both, spec.clone(), true)
            .unwrap();
        assert_eq!(saved.len(), 2);
        assert_eq!(saved[0].id, "j");
        assert!(saved.iter().all(|j| j.group_id == "j"));
        let (saved, _) = service
            .save_job_group(Some("j"), &["f".to_string()], spec, true)
            .unwrap();
        assert_eq!(service.jobs().unwrap(), saved);
    }

    #[test]
    fn job_keys_come_from_the_name_and_stay_unique() {
        assert_eq!(unique_key("Nightly Audit", &[]), "nightly-audit");
        let taken = ["test".to_string(), "test-2".to_string()];
        assert_eq!(unique_key("test", &taken), "test-3");
    }

    #[test]
    fn jobs_and_runs_are_stored() {
        let service = service_with_job();
        let store = &service.store;
        let mut j = job(Some(5), true);
        j.enabled = false;
        store.put_job(&j).unwrap();
        assert_eq!(service.jobs().unwrap(), vec![j.clone()]);

        let r = service.add_job_run("j", RunStatus::Running, None).unwrap();
        assert_eq!(service.active_job_runs().unwrap(), vec![r.clone()]);
        let done = service
            .update_job_run(JobRun {
                status: RunStatus::Done,
                ..r
            })
            .unwrap();
        assert!(done.finished_at.is_some());
        assert!(service.active_job_runs().unwrap().is_empty());

        store.delete_project("p").unwrap();
        assert!(service.jobs().unwrap().is_empty());
        assert!(service.job_runs("j").unwrap().is_empty());
    }
}
