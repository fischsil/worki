use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use serde::de::DeserializeOwned;
use serde::Serialize;
use tokio::sync::Notify;

use crate::config::RepoConfig;
use crate::definitions::Definitions;
use crate::model::*;
use worki_isolation::{Backend, Launch, LaunchRequest, Outdated, Resources, Workspace};

use crate::openers::{self, OpenerSettings};
use crate::setup::{run_captured, run_logged, run_streamed, SNIPPET_WRAPPER};
use crate::store::Store;
use crate::{agents, git, github, paths, secrets, Error, Host, Result};

mod accounts;
mod agent_setup;
mod definitions;
mod environments;
mod git_ops;
mod new_project;
mod settings;
mod snapshots;
mod worktrees;

pub use definitions::Draft;
pub use new_project::ProjectFiles;

const AGENT_SETTINGS_KEY: &str = "agents";
const ISOLATION_SETTINGS_KEY: &str = "isolation";
const OPENER_SETTINGS_KEY: &str = "openers";
const SSH_HOSTS_KEY: &str = "sshHosts";
const SAVED_SESSIONS_KEY: &str = "agentSessions";
/// Per-worktree isolation choices, keyed by worktree path.
const WORKTREE_ISOLATION_KEY: &str = "worktreeIsolation";
const SNAPSHOTS_KEY: &str = "snapshots";
/// The ones of them that a setting starts, or once started, environments from.
const USED_SNAPSHOTS_KEY: &str = "usedSnapshots";
const KEEP_AWAKE_KEY: &str = "keepAwake";
const BROWSER_ACCESS_KEY: &str = "browserAccess";
const BROWSER_REMOTE_KEY: &str = "browserRemote";
/// Browsers' Web Push subscriptions, as `PushSubscription.toJSON()` gave them.
const PUSH_SUBSCRIPTIONS_KEY: &str = "pushSubscriptions";
const SNAPSHOT_CLEANUP_KEY: &str = "snapshotCleanup";
/// [`ProjectEnvironment`]s by project id, where they aren't the default.
const PROJECT_ENVIRONMENTS_KEY: &str = "projectEnvironments";

type WorktreeChoices = BTreeMap<String, ProjectIsolation>;

/// Where Claude Code keeps its files for a project's sessions, and how they sign in.
#[derive(Debug, Clone)]
pub struct ClaudeHome {
    /// The account sessions sign in with; `None` when they sign in themselves.
    pub account: Option<String>,
    pub sign_in: AccountSignIn,
    /// Claude Code's config folder (`CLAUDE_CONFIG_DIR`): the project's or the worktree's.
    pub dir: PathBuf,
    /// The account's login folder (`CLAUDE_SECURESTORAGE_CONFIG_DIR`), when sessions sign in with
    /// the account's login.
    pub login_dir: Option<PathBuf>,
}

/// Prints the folder and the home folder, resolved, then exits 3 when the folder or one above it
/// has a `.git`: in one round trip, and without git, which the host may not have.
const PLAIN_FOLDER_SCRIPT: &str = r#"cd "$1" || exit 4
d=$(pwd -P)
printf '%s\n' "$d"
(cd "$HOME" && pwd -P)
while :; do
  [ -e "$d/.git" ] && exit 3
  [ "$d" = / ] && exit 0
  d=$(dirname "$d")
done"#;

pub struct ProjectService {
    pub(crate) store: Store,
    worki_dir: PathBuf,
    definitions: Definitions,
    move_to_trash: fn(&Path) -> anyhow::Result<()>,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct CreatedWorktree {
    pub worktree: Worktree,
    pub setup_error: Option<String>,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SetupScripts {
    pub project: Option<String>,
    pub repo_file: Option<String>,
}

impl SetupScripts {
    /// The project's own script wins over the shared `.worki.toml`.
    pub fn effective(&self) -> Option<&str> {
        self.project
            .as_deref()
            .or(self.repo_file.as_deref())
            .filter(|s| !s.trim().is_empty())
    }
}

impl ProjectService {
    pub fn new(store: Store) -> Self {
        Self {
            store,
            worki_dir: paths::worki_dir(),
            definitions: Definitions::personal(paths::definitions_dir()),
            move_to_trash: worki_isolation::os::move_to_trash,
        }
    }

    /// Creates new projects in `dir` and deletes their files with `move_to_trash`, so tests leave the
    /// user's home and Trash alone.
    pub fn with_worki_dir(
        self,
        dir: PathBuf,
        move_to_trash: fn(&Path) -> anyhow::Result<()>,
    ) -> Self {
        Self {
            definitions: Definitions::personal(dir.join(".worki")),
            worki_dir: dir,
            move_to_trash,
            ..self
        }
    }

    pub fn open_default() -> Result<Self> {
        Ok(Self::new(Store::open(&paths::data_dir().join("worki.db"))?))
    }

    pub fn list_projects(&self) -> Result<Vec<Project>> {
        self.store.list_projects()
    }

    pub fn project(&self, id: &str) -> Result<Project> {
        self.store.get_project(id)
    }

    pub async fn add_project(&self, path: &Path) -> Result<Project> {
        self.add_project_on(Host::Local, None, path, None).await
    }

    /// Adds a repository that lives on `remote.host`; `path` is a path on that host.
    pub async fn add_remote_project(&self, remote: Remote, path: &Path) -> Result<Project> {
        let remote = self.with_saved_host(remote)?;
        remote.target().validate().map_err(Error::isolation)?;
        self.add_project_on(Host::Ssh(remote.target()), Some(remote), path, None)
            .await
    }

    async fn add_project_on(
        &self,
        host: Host,
        remote: Option<Remote>,
        path: &Path,
        name: Option<&str>,
    ) -> Result<Project> {
        let path = host.expand_tilde(path).await?;
        let (repo, kind) = match git::main_checkout(&host, &path).await? {
            Some(repo) => (repo, ProjectKind::Git),
            None => (self.plain_folder(&host, &path).await?, ProjectKind::Folder),
        };
        if self
            .store
            .find_by_repo(
                &repo,
                remote.as_ref().map(|r| r.target().display()).as_deref(),
            )?
            .is_some()
        {
            return Err(Error::ProjectExists(repo));
        }
        let name = name
            .map(str::to_owned)
            .or_else(|| Some(repo.file_name()?.to_string_lossy().into_owned()))
            .unwrap_or_else(|| "project".into());
        let (default_base, worktree_root) = match kind {
            ProjectKind::Folder => (String::new(), repo.clone()),
            ProjectKind::Git => {
                let config_base = RepoConfig::load(&host, &repo)
                    .await
                    .ok()
                    .flatten()
                    .and_then(|c| c.worktree.base);
                let default_base = match config_base {
                    Some(base) => base,
                    None => git::default_base(&host, &repo).await,
                };
                let worktree_root = match &host {
                    Host::Local => paths::default_worktree_root(&name),
                    Host::Ssh(_) => host
                        .home()
                        .await?
                        .join("worki/worktrees")
                        .join(paths::slug(&name)),
                };
                (default_base, worktree_root)
            }
        };
        let project = Project {
            id: uuid::Uuid::new_v4().to_string(),
            worktree_root,
            name,
            repo_path: repo,
            kind,
            default_base,
            isolation: ProjectIsolation::Inherit,
            setup_script: None,
            remote,
        };
        self.store.insert_project(&project)?;
        Ok(project)
    }

    pub fn update_project(&self, id: &str, patch: ProjectPatch) -> Result<Project> {
        let mut p = self.store.get_project(id)?;
        if let Some(name) = patch.name.filter(|n| !n.trim().is_empty()) {
            p.name = name.trim().into();
        }
        if let Some(root) = patch.worktree_root.filter(|_| !p.is_folder()) {
            p.worktree_root = if p.remote.is_some() {
                root
            } else {
                paths::expand_tilde(&root)
            };
        }
        if let Some(base) = patch
            .default_base
            .filter(|b| !b.trim().is_empty() && !p.is_folder())
        {
            p.default_base = base.trim().into();
        }
        if let Some(isolation) = patch.isolation {
            isolation
                .resolve(&Isolation::None)
                .validate()
                .map_err(Error::isolation)?;
            p.isolation = isolation;
        }
        if let Some(script) = patch.setup_script {
            p.setup_script = Some(script).filter(|s| !s.trim().is_empty());
        }
        if let (Some(remote), true) = (patch.remote, p.remote.is_some()) {
            let remote = self.with_saved_host(remote)?;
            remote.target().validate().map_err(Error::isolation)?;
            p.remote = Some(remote);
        }
        self.store.update_project(&p)?;
        Ok(p)
    }

    /// Removes the project from worki and cleans up its isolation (environments, access
    /// grants). When the isolation can't be reached (engine stopped or gone), the project is still
    /// removed and the cleanup is skipped with a warning.
    pub async fn remove_project(&self, id: &str) -> Result<Option<String>> {
        let project = self.store.get_project(id)?;
        let isolations = self.project_isolations(&project)?;
        let warnings = self.forget_environments(&project, isolations).await?;
        let mut choices = self.worktree_choices()?;
        choices.retain(|path, _| !project.contains(Path::new(path)));
        self.save_worktree_choices(&choices)?;
        let scope = secrets::project_scope(id);
        for name in self.agent_settings()?.secret_names(&scope) {
            secrets::delete(&scope, name)?;
        }
        self.update_agent_settings(|s| {
            for choices in s.account_choices.values_mut() {
                choices.remove(id);
            }
            s.project_sign_in.remove(id);
            s.secrets.remove(&scope);
            s.variables.remove(&scope);
        })?;
        let mut environments = self.project_environments()?;
        environments.remove(id);
        for environment in environments.values_mut() {
            if let DelegationAccess::Projects { projects } = &mut environment.delegation {
                projects.retain(|p| p != id);
            }
        }
        self.store
            .set_setting(PROJECT_ENVIRONMENTS_KEY, &environments)?;
        if let Some(mut openers) = self
            .store
            .get_setting::<OpenerSettings>(OPENER_SETTINGS_KEY)?
        {
            if openers.project_defaults.remove(id).is_some() {
                self.save_opener_settings(&openers)?;
            }
        }
        let own = paths::project_dir(id);
        if own.exists() {
            std::fs::remove_dir_all(&own)?;
        }
        self.store.delete_project(id)?;
        Ok((!warnings.is_empty()).then(|| warnings.join("\n")))
    }

    /// The isolations the project's worktrees use: the project's own and worktree choices.
    fn project_isolations(&self, project: &Project) -> Result<Vec<Isolation>> {
        let global = self.isolation_settings()?.default;
        let mut isolations = vec![self.isolation_for(project)?];
        let worktree_isolations = self
            .worktree_choices()?
            .into_iter()
            .filter(|(path, choice)| {
                *choice != ProjectIsolation::Inherit && project.contains(Path::new(path))
            })
            .map(|(_, choice)| choice.resolve(&global));
        push_unique(&mut isolations, worktree_isolations);
        isolations.retain(|i| *i != Isolation::None);
        Ok(isolations)
    }

    /// Removes the project's environments in `isolations`. Isolations that can't be reached are
    /// skipped, with a warning each.
    async fn forget_environments(
        &self,
        project: &Project,
        isolations: Vec<Isolation>,
    ) -> Result<Vec<String>> {
        let mut warnings = Vec::new();
        for isolation in isolations {
            let ws = Self::workspace(project, None);
            let label = isolation.label();
            let skipped = blocking(move || {
                let backend = isolation.backend();
                if let Err(e) = backend.ready() {
                    return Ok(Some(format!("Skipped cleaning up {label}: {e:#}")));
                }
                backend.forget_project(&ws).map(|_| None)
            })
            .await?;
            warnings.extend(skipped);
        }
        Ok(warnings)
    }

    pub fn reorder_projects(&self, ids: &[String]) -> Result<()> {
        self.store.reorder_projects(ids)
    }
}

async fn find_worktree(host: &Host, repo: &Path, path: &Path) -> Result<Worktree> {
    let wanted = host.canonical(path).await;
    let mut found = None;
    for w in git::worktrees(host, repo).await? {
        if w.path == wanted
            || w.path == path
            || (!host.is_remote() && host.canonical(&w.path).await == wanted)
        {
            found = Some(w);
            break;
        }
    }
    found.ok_or_else(|| Error::Git {
        args: "worktree list".into(),
        stderr: format!("no worktree at {}", path.display()),
    })
}

async fn run_script(
    isolation: &Isolation,
    worktree: &Path,
    script: &str,
    env: Vec<(String, String)>,
    log: impl Fn(LogLine) + Send + Sync + Clone + 'static,
) -> Result<()> {
    let req = LaunchRequest {
        cwd: worktree.to_path_buf(),
        command: Some(script.to_owned()),
        interactive: false,
        stdin: false,
        env,
        session: None,
    };
    let isolation = isolation.clone();
    let launch = blocking(move || isolation.backend().launch(&req)).await?;
    run_logged(launch, log).await
}

/// Runs blocking isolation work (backend calls may shell out or talk SSH) off the async runtime.
pub(crate) async fn blocking<T: Send + 'static>(
    f: impl FnOnce() -> anyhow::Result<T> + Send + 'static,
) -> Result<T> {
    tokio::task::spawn_blocking(crate::trace::carry(f))
        .await
        .map_err(|e| Error::Isolation(e.to_string()))?
        .map_err(Error::isolation)
}

fn push_unique<T: PartialEq>(all: &mut Vec<T>, more: impl IntoIterator<Item = T>) {
    for i in more {
        if !all.contains(&i) {
            all.push(i);
        }
    }
}

fn path_key(path: &Path) -> String {
    path.to_string_lossy().into_owned()
}
