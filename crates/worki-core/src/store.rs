use std::path::{Path, PathBuf};
use std::sync::Mutex;

use rusqlite::{params, Connection, OptionalExtension, Row};

use crate::jobs::{Job, JobRun, RunStatus};
use crate::model::{Project, ProjectKind};
use crate::{Error, Result};

const MIGRATIONS: &[&str] = &[
    r#"
    CREATE TABLE projects (
        id            TEXT PRIMARY KEY,
        name          TEXT NOT NULL,
        repo_path     TEXT NOT NULL UNIQUE,
        worktree_root TEXT NOT NULL,
        default_base  TEXT NOT NULL,
        run_as        TEXT NOT NULL,
        setup_script  TEXT,
        position      INTEGER NOT NULL,
        created_at    INTEGER NOT NULL DEFAULT (unixepoch())
    );
    CREATE TABLE settings (
        key   TEXT PRIMARY KEY,
        value TEXT NOT NULL
    );
"#,
    r#"
    CREATE TABLE projects_v2 (
        id            TEXT PRIMARY KEY,
        name          TEXT NOT NULL,
        repo_path     TEXT NOT NULL,
        worktree_root TEXT NOT NULL,
        default_base  TEXT NOT NULL,
        run_as        TEXT NOT NULL,
        setup_script  TEXT,
        position      INTEGER NOT NULL,
        created_at    INTEGER NOT NULL DEFAULT (unixepoch()),
        remote        TEXT
    );
    INSERT INTO projects_v2 (id, name, repo_path, worktree_root, default_base, run_as, setup_script, position, created_at)
        SELECT id, name, repo_path, worktree_root, default_base, run_as, setup_script, position, created_at FROM projects;
    DROP TABLE projects;
    ALTER TABLE projects_v2 RENAME TO projects;
"#,
    r#"
    ALTER TABLE projects ADD COLUMN kind TEXT NOT NULL DEFAULT 'git';
"#,
    r#"
    CREATE TABLE jobs (
        id            TEXT PRIMARY KEY,
        project_id    TEXT NOT NULL REFERENCES projects(id) ON DELETE CASCADE,
        spec          TEXT NOT NULL,
        enabled       INTEGER NOT NULL,
        next_run_at   INTEGER,
        worktree_path TEXT,
        created_at    INTEGER NOT NULL
    );
    CREATE TABLE job_runs (
        id            TEXT PRIMARY KEY,
        job_id        TEXT NOT NULL REFERENCES jobs(id) ON DELETE CASCADE,
        started_at    INTEGER NOT NULL,
        finished_at   INTEGER,
        status        TEXT NOT NULL,
        message       TEXT,
        session_id    TEXT,
        worktree_path TEXT,
        seen          INTEGER NOT NULL DEFAULT 0
    );
    CREATE INDEX job_runs_by_job ON job_runs (job_id, started_at);
    CREATE INDEX job_runs_active ON job_runs (status) WHERE status IN ('running', 'waiting');
"#,
    r#"
    ALTER TABLE jobs ADD COLUMN key TEXT NOT NULL DEFAULT '';
    UPDATE jobs SET key = substr(id, 1, 8);
    CREATE UNIQUE INDEX jobs_by_key ON jobs (project_id, key);
"#,
    r#"
    CREATE INDEX job_runs_by_session ON job_runs (session_id);
"#,
    r#"
    CREATE TABLE workflow_runs (
        id            TEXT PRIMARY KEY,
        project_id    TEXT NOT NULL REFERENCES projects(id) ON DELETE CASCADE,
        job_run_id    TEXT REFERENCES job_runs(id) ON DELETE CASCADE,
        worktree_path TEXT NOT NULL,
        plan          TEXT NOT NULL,
        status        TEXT NOT NULL,
        message       TEXT,
        steps         TEXT NOT NULL,
        started_at    INTEGER NOT NULL,
        finished_at   INTEGER,
        seen          INTEGER NOT NULL DEFAULT 0
    );
    CREATE INDEX workflow_runs_active ON workflow_runs (status) WHERE status IN ('running', 'waiting');
    CREATE INDEX workflow_runs_by_job_run ON workflow_runs (job_run_id);
"#,
    r#"
    ALTER TABLE jobs ADD COLUMN group_id TEXT;
"#,
    r#"
    ALTER TABLE workflow_runs ADD COLUMN workflow_id TEXT;
    UPDATE workflow_runs SET workflow_id = json_extract(plan, '$.workflowId');
    CREATE INDEX workflow_runs_by_workflow ON workflow_runs (workflow_id, started_at);
"#,
];

const SELECT_JOB: &str =
    "SELECT id, project_id, spec, enabled, next_run_at, worktree_path, created_at, key, group_id FROM jobs";
/// Job runs as the UI and scheduler see them: a run of a workflow job takes its state from its
/// workflow run, which is the only copy of it.
const JOB_RUNS: &str = "(SELECT r.rowid AS rowid, r.id, r.job_id, r.started_at, r.session_id,
        CASE WHEN w.id IS NULL THEN r.finished_at ELSE w.finished_at END AS finished_at,
        COALESCE(w.status, r.status) AS status,
        CASE WHEN w.id IS NULL THEN r.message ELSE w.message END AS message,
        COALESCE(w.worktree_path, r.worktree_path) AS worktree_path,
        (r.seen OR COALESCE(w.seen, 0)) AS seen,
        w.id AS workflow_run_id
    FROM job_runs r LEFT JOIN workflow_runs w ON w.job_run_id = r.id) job_runs";

const SELECT_RUN: &str = "SELECT id, job_id, started_at, finished_at, status, message, session_id, worktree_path, seen FROM";

const SELECT_PROJECT: &str =
    "SELECT id, name, repo_path, worktree_root, default_base, run_as, setup_script, remote, kind FROM projects";

pub struct Store {
    conn: Mutex<Connection>,
}

impl Store {
    pub fn open(path: &Path) -> Result<Self> {
        if let Some(dir) = path.parent() {
            std::fs::create_dir_all(dir)?;
        }
        Self::init(Connection::open(path)?)
    }

    pub fn in_memory() -> Result<Self> {
        Self::init(Connection::open_in_memory()?)
    }

    fn init(conn: Connection) -> Result<Self> {
        conn.pragma_update(None, "journal_mode", "WAL")?;
        conn.pragma_update(None, "foreign_keys", "ON")?;
        let version: usize = conn.pragma_query_value(None, "user_version", |r| r.get(0))?;
        for (i, sql) in MIGRATIONS.iter().enumerate().skip(version) {
            conn.execute_batch(sql)?;
            conn.pragma_update(None, "user_version", i + 1)?;
        }
        Ok(Self {
            conn: Mutex::new(conn),
        })
    }

    pub(crate) fn conn(&self) -> std::sync::MutexGuard<'_, Connection> {
        self.conn.lock().unwrap_or_else(|e| e.into_inner())
    }

    pub fn list_projects(&self) -> Result<Vec<Project>> {
        let conn = self.conn();
        let mut stmt = conn.prepare(&format!("{SELECT_PROJECT} ORDER BY position, created_at"))?;
        let rows = stmt.query_map([], row_to_project)?;
        Ok(rows.collect::<rusqlite::Result<_>>()?)
    }

    pub fn get_project(&self, id: &str) -> Result<Project> {
        self.conn()
            .query_row(
                &format!("{SELECT_PROJECT} WHERE id = ?1"),
                [id],
                row_to_project,
            )
            .optional()?
            .ok_or_else(|| Error::ProjectNotFound(id.into()))
    }

    /// The project for `repo` on `host` (`user@host:port` as displayed; `None` for this Mac).
    pub fn find_by_repo(&self, repo: &Path, host: Option<&str>) -> Result<Option<String>> {
        Ok(self
            .list_projects()?
            .into_iter()
            .find(|p| {
                p.repo_path == repo
                    && p.remote.as_ref().map(|r| r.target().display()).as_deref() == host
            })
            .map(|p| p.id))
    }

    pub fn insert_project(&self, p: &Project) -> Result<()> {
        self.conn().execute(
            "INSERT INTO projects (id, name, repo_path, worktree_root, default_base, run_as, setup_script, remote, kind, position)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, (SELECT COALESCE(MAX(position), -1) + 1 FROM projects))",
            params![
                p.id,
                p.name,
                p.repo_path.to_string_lossy(),
                p.worktree_root.to_string_lossy(),
                p.default_base,
                serde_json::to_string(&p.isolation)?,
                p.setup_script,
                p.remote.as_ref().map(serde_json::to_string).transpose()?,
                p.kind.as_str(),
            ],
        )?;
        Ok(())
    }

    pub fn update_project(&self, p: &Project) -> Result<()> {
        let changed = self.conn().execute(
            "UPDATE projects SET name = ?2, worktree_root = ?3, default_base = ?4, run_as = ?5, setup_script = ?6,
             remote = ?7 WHERE id = ?1",
            params![
                p.id,
                p.name,
                p.worktree_root.to_string_lossy(),
                p.default_base,
                serde_json::to_string(&p.isolation)?,
                p.setup_script,
                p.remote.as_ref().map(serde_json::to_string).transpose()?,
            ],
        )?;
        if changed == 0 {
            return Err(Error::ProjectNotFound(p.id.clone()));
        }
        Ok(())
    }

    pub fn delete_project(&self, id: &str) -> Result<()> {
        self.conn()
            .execute("DELETE FROM projects WHERE id = ?1", [id])?;
        Ok(())
    }

    pub fn get_setting<T: serde::de::DeserializeOwned>(&self, key: &str) -> Result<Option<T>> {
        let value: Option<String> = self
            .conn()
            .query_row("SELECT value FROM settings WHERE key = ?1", [key], |r| {
                r.get(0)
            })
            .optional()?;
        Ok(value.map(|v| serde_json::from_str(&v)).transpose()?)
    }

    pub fn set_setting<T: serde::Serialize>(&self, key: &str, value: &T) -> Result<()> {
        self.conn().execute(
            "INSERT INTO settings (key, value) VALUES (?1, ?2)
             ON CONFLICT(key) DO UPDATE SET value = excluded.value",
            params![key, serde_json::to_string(value)?],
        )?;
        Ok(())
    }

    pub fn list_jobs(&self) -> Result<Vec<Job>> {
        self.query_all(&format!("{SELECT_JOB} ORDER BY created_at"), [], row_to_job)
    }

    pub fn get_job(&self, id: &str) -> Result<Job> {
        self.conn()
            .query_row(&format!("{SELECT_JOB} WHERE id = ?1"), [id], row_to_job)
            .optional()?
            .ok_or_else(|| Error::Job(format!("job not found: {id}")))
    }

    pub fn put_job(&self, job: &Job) -> Result<()> {
        self.conn().execute(
            "INSERT INTO jobs (id, project_id, spec, enabled, next_run_at, worktree_path, created_at, key, group_id)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9)
             ON CONFLICT(id) DO UPDATE SET project_id = excluded.project_id, spec = excluded.spec,
             enabled = excluded.enabled, next_run_at = excluded.next_run_at,
             worktree_path = excluded.worktree_path, key = excluded.key, group_id = excluded.group_id",
            params![
                job.id,
                job.project_id,
                serde_json::to_string(&job.spec)?,
                job.enabled,
                job.next_run_at,
                job.worktree_path.as_ref().map(|p| p.to_string_lossy().into_owned()),
                job.created_at,
                job.key,
                job.group_id,
            ],
        )?;
        Ok(())
    }

    pub fn delete_job(&self, id: &str) -> Result<()> {
        self.conn()
            .execute("DELETE FROM jobs WHERE id = ?1", [id])?;
        Ok(())
    }

    /// Newest first.
    pub fn job_runs(&self, job_id: &str, limit: usize) -> Result<Vec<JobRun>> {
        self.query_runs(
            &format!(
                "{SELECT_RUN} {JOB_RUNS} WHERE job_id = ?1 ORDER BY started_at DESC, rowid DESC LIMIT ?2"
            ),
            params![job_id, limit],
        )
    }

    pub fn get_job_run(&self, id: &str) -> Result<JobRun> {
        self.conn()
            .query_row(
                &format!("{SELECT_RUN} {JOB_RUNS} WHERE id = ?1"),
                [id],
                row_to_run,
            )
            .optional()?
            .ok_or_else(|| Error::Job(format!("run not found: {id}")))
    }

    pub fn active_job_runs(&self) -> Result<Vec<JobRun>> {
        self.query_runs(
            &format!("{SELECT_RUN} {JOB_RUNS} WHERE status IN ('running', 'waiting')"),
            [],
        )
    }

    pub fn active_chat_job_runs(&self) -> Result<Vec<JobRun>> {
        self.query_runs(
            &format!(
                "{SELECT_RUN} {JOB_RUNS} WHERE status IN ('running', 'waiting')
                 AND workflow_run_id IS NULL"
            ),
            [],
        )
    }

    /// Failed or waiting runs the user hasn't opened or dismissed, newest first.
    pub fn runs_needing_user(&self, job_id: &str) -> Result<Vec<JobRun>> {
        self.query_runs(
            &format!(
                "{SELECT_RUN} {JOB_RUNS} WHERE job_id = ?1 AND seen = 0 AND status IN ('failed', 'waiting')
                 ORDER BY started_at DESC, rowid DESC"
            ),
            [job_id],
        )
    }

    pub fn job_runs_with_sessions(&self, job_id: &str) -> Result<Vec<JobRun>> {
        self.query_runs(
            &format!("{SELECT_RUN} {JOB_RUNS} WHERE job_id = ?1 AND session_id IS NOT NULL"),
            [job_id],
        )
    }

    pub fn job_runs_in(&self, worktree: &Path) -> Result<Vec<JobRun>> {
        self.query_runs(
            &format!("{SELECT_RUN} {JOB_RUNS} WHERE worktree_path = ?1 AND session_id IS NOT NULL"),
            [worktree.to_string_lossy()],
        )
    }

    pub fn job_run_by_session(&self, session_id: &str) -> Result<Option<JobRun>> {
        Ok(self
            .conn()
            .query_row(
                &format!(
                    "{SELECT_RUN} {JOB_RUNS} WHERE session_id = ?1 ORDER BY started_at DESC, rowid DESC LIMIT 1"
                ),
                [session_id],
                row_to_run,
            )
            .optional()?)
    }

    pub fn last_session_run(&self, job_id: &str) -> Result<Option<JobRun>> {
        Ok(self
            .conn()
            .query_row(
                &format!(
                    "{SELECT_RUN} {JOB_RUNS} WHERE job_id = ?1 AND session_id IS NOT NULL
                     AND status NOT IN ('running', 'waiting') ORDER BY started_at DESC, rowid DESC LIMIT 1"
                ),
                [job_id],
                row_to_run,
            )
            .optional()?)
    }

    pub fn due_jobs(&self, now: i64) -> Result<Vec<Job>> {
        self.query_all(
            &format!("{SELECT_JOB} WHERE enabled = 1 AND next_run_at <= ?1 ORDER BY next_run_at"),
            [now],
            row_to_job,
        )
    }

    fn query_runs(&self, sql: &str, params: impl rusqlite::Params) -> Result<Vec<JobRun>> {
        self.query_all(sql, params, row_to_run)
    }

    pub(crate) fn query_all<T>(
        &self,
        sql: &str,
        params: impl rusqlite::Params,
        map: fn(&Row) -> rusqlite::Result<T>,
    ) -> Result<Vec<T>> {
        let conn = self.conn();
        let mut stmt = conn.prepare(sql)?;
        let rows = stmt.query_map(params, map)?;
        Ok(rows.collect::<rusqlite::Result<_>>()?)
    }

    pub fn put_job_run(&self, run: &JobRun) -> Result<()> {
        self.conn().execute(
            "INSERT INTO job_runs (id, job_id, started_at, finished_at, status, message, session_id, worktree_path, seen)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9)
             ON CONFLICT(id) DO UPDATE SET finished_at = excluded.finished_at, status = excluded.status,
             message = excluded.message, session_id = excluded.session_id,
             worktree_path = excluded.worktree_path, seen = excluded.seen",
            params![
                run.id,
                run.job_id,
                run.started_at,
                run.finished_at,
                run.status.as_str(),
                run.message,
                run.session_id,
                run.worktree_path.as_ref().map(|p| p.to_string_lossy().into_owned()),
                run.seen,
            ],
        )?;
        Ok(())
    }

    /// Keeps the newest `keep` runs of a job that started after `since`, and every active run.
    pub fn prune_job_runs(&self, job_id: &str, keep: usize, since: i64) -> Result<()> {
        self.conn().execute(
            &format!(
                "DELETE FROM job_runs WHERE id IN (
                    SELECT id FROM {JOB_RUNS} WHERE job_id = ?1 AND status NOT IN ('running', 'waiting')
                    AND (started_at < ?3 OR id NOT IN (
                        SELECT id FROM job_runs WHERE job_id = ?1 ORDER BY started_at DESC, rowid DESC LIMIT ?2)))"
            ),
            params![job_id, keep, since],
        )?;
        Ok(())
    }

    pub fn reorder_projects(&self, ids: &[String]) -> Result<()> {
        let mut conn = self.conn();
        let tx = conn.transaction()?;
        for (pos, id) in ids.iter().enumerate() {
            tx.execute(
                "UPDATE projects SET position = ?2 WHERE id = ?1",
                params![id, pos],
            )?;
        }
        tx.commit()?;
        Ok(())
    }
}

pub(crate) fn json_column<T: serde::de::DeserializeOwned>(
    r: &Row,
    i: usize,
) -> rusqlite::Result<Option<T>> {
    let Some(text) = r.get::<_, Option<String>>(i)? else {
        return Ok(None);
    };
    serde_json::from_str(&text).map(Some).map_err(|e| {
        rusqlite::Error::FromSqlConversionFailure(i, rusqlite::types::Type::Text, Box::new(e))
    })
}

fn row_to_project(r: &Row) -> rusqlite::Result<Project> {
    let isolation = json_column(r, 5)?.unwrap_or_default();
    Ok(Project {
        id: r.get(0)?,
        name: r.get(1)?,
        repo_path: PathBuf::from(r.get::<_, String>(2)?),
        worktree_root: PathBuf::from(r.get::<_, String>(3)?),
        default_base: r.get(4)?,
        isolation,
        setup_script: r.get(6)?,
        remote: json_column(r, 7)?,
        kind: ProjectKind::parse(&r.get::<_, String>(8)?),
    })
}

fn row_to_job(r: &Row) -> rusqlite::Result<Job> {
    let id: String = r.get(0)?;
    Ok(Job {
        group_id: r.get::<_, Option<String>>(8)?.unwrap_or_else(|| id.clone()),
        id,
        project_id: r.get(1)?,
        spec: json_column(r, 2)?.ok_or(rusqlite::Error::InvalidColumnType(
            2,
            "spec".into(),
            rusqlite::types::Type::Null,
        ))?,
        enabled: r.get(3)?,
        next_run_at: r.get(4)?,
        worktree_path: r.get::<_, Option<String>>(5)?.map(PathBuf::from),
        created_at: r.get(6)?,
        key: r.get(7)?,
    })
}

fn row_to_run(r: &Row) -> rusqlite::Result<JobRun> {
    Ok(JobRun {
        id: r.get(0)?,
        job_id: r.get(1)?,
        started_at: r.get(2)?,
        finished_at: r.get(3)?,
        status: RunStatus::parse(&r.get::<_, String>(4)?),
        message: r.get(5)?,
        session_id: r.get(6)?,
        worktree_path: r.get::<_, Option<String>>(7)?.map(PathBuf::from),
        seen: r.get(8)?,
    })
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use worki_isolation::ProjectIsolation;

    pub(crate) fn project(id: &str, repo: &str) -> Project {
        Project {
            id: id.into(),
            name: id.into(),
            repo_path: repo.into(),
            worktree_root: "/w".into(),
            default_base: "main".into(),
            isolation: ProjectIsolation::MacUser {
                user: "_worki_x".into(),
            },
            setup_script: Some("echo hi".into()),
            remote: None,
            kind: ProjectKind::Git,
        }
    }

    #[test]
    fn crud_roundtrip() {
        let store = Store::in_memory().unwrap();
        store.insert_project(&project("a", "/r/a")).unwrap();
        store.insert_project(&project("b", "/r/b")).unwrap();
        let mut remote = project("c", "/r/a");
        remote.remote = Some(crate::model::Remote {
            host: "devbox".into(),
            user: None,
            port: None,
            keep_alive: true,
            host_id: None,
        });
        store.insert_project(&remote).unwrap();
        let mut folder = project("d", "/r/d");
        folder.kind = ProjectKind::Folder;
        store.insert_project(&folder).unwrap();
        assert_eq!(store.get_project("d").unwrap().kind, ProjectKind::Folder);
        assert_eq!(store.get_project("a").unwrap().kind, ProjectKind::Git);
        store.delete_project("d").unwrap();
        assert_eq!(
            store
                .find_by_repo(Path::new("/r/a"), Some("devbox"))
                .unwrap()
                .as_deref(),
            Some("c")
        );
        assert_eq!(
            store
                .find_by_repo(Path::new("/r/a"), None)
                .unwrap()
                .as_deref(),
            Some("a")
        );
        assert_eq!(
            store.get_project("c").unwrap().remote.unwrap().host,
            "devbox"
        );
        store.delete_project("c").unwrap();

        let mut a = store.get_project("a").unwrap();
        assert_eq!(
            a.isolation,
            ProjectIsolation::MacUser {
                user: "_worki_x".into()
            }
        );
        a.name = "renamed".into();
        a.setup_script = None;
        store.update_project(&a).unwrap();
        let a = store.get_project("a").unwrap();
        assert_eq!((a.name.as_str(), a.setup_script), ("renamed", None));

        store.reorder_projects(&["b".into(), "a".into()]).unwrap();
        let ids: Vec<_> = store
            .list_projects()
            .unwrap()
            .into_iter()
            .map(|p| p.id)
            .collect();
        assert_eq!(ids, ["b", "a"]);

        assert_eq!(
            store
                .find_by_repo(Path::new("/r/b"), None)
                .unwrap()
                .as_deref(),
            Some("b")
        );

        assert_eq!(store.get_setting::<Vec<u8>>("k").unwrap(), None);
        store.set_setting("k", &vec![1u8, 2]).unwrap();
        store.set_setting("k", &vec![3u8]).unwrap();
        assert_eq!(store.get_setting::<Vec<u8>>("k").unwrap(), Some(vec![3]));
        store.delete_project("b").unwrap();
        assert!(matches!(
            store.get_project("b"),
            Err(Error::ProjectNotFound(_))
        ));
    }
}
