use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};
pub use worki_isolation::{Isolation, ProjectIsolation, ProjectKind};

mod repo;
mod settings;
#[cfg(test)]
mod tests;

pub use repo::*;
pub use settings::*;

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Project {
    pub id: String,
    pub name: String,
    pub repo_path: PathBuf,
    #[serde(default)]
    pub kind: ProjectKind,
    pub worktree_root: PathBuf,
    pub default_base: String,
    pub isolation: ProjectIsolation,
    pub setup_script: Option<String>,
    /// Set when the repository lives on another machine; paths are then paths on that host.
    #[serde(default)]
    pub remote: Option<Remote>,
}

impl Project {
    pub fn is_folder(&self) -> bool {
        self.kind == ProjectKind::Folder
    }

    /// Whether `path` is the repository folder itself, which some isolations refuse. A plain
    /// folder has no main checkout: the folder is its only workspace.
    pub fn is_main_checkout(&self, path: &Path) -> bool {
        !self.is_folder() && worki_isolation::same_dir(path, &self.repo_path)
    }

    /// Whether `path` is in the main checkout or under the worktree folder.
    pub fn contains(&self, path: &Path) -> bool {
        path.starts_with(&self.repo_path) || path.starts_with(&self.worktree_root)
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct Remote {
    /// Host name or `~/.ssh/config` alias.
    pub host: String,
    /// Login name; unset uses the SSH config or the local user name.
    #[serde(default)]
    pub user: Option<String>,
    /// Unset uses the SSH config or 22.
    #[serde(default)]
    pub port: Option<u16>,
    /// Run sessions in tmux on the host so they outlive worki and the connection.
    pub keep_alive: bool,
    /// The saved host these connection settings come from; they follow its changes.
    #[serde(default)]
    pub host_id: Option<String>,
}

impl Remote {
    pub fn target(&self) -> worki_isolation::ssh::SshTarget {
        worki_isolation::ssh::SshTarget::new(self.host.clone(), self.user.clone(), self.port)
    }
}

/// Connection settings saved once and shared by remote projects.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct SshHost {
    pub id: String,
    pub name: String,
    pub host: String,
    #[serde(default)]
    pub user: Option<String>,
    #[serde(default)]
    pub port: Option<u16>,
}

impl SshHost {
    pub fn target(&self) -> worki_isolation::ssh::SshTarget {
        worki_isolation::ssh::SshTarget::new(self.host.clone(), self.user.clone(), self.port)
    }

    pub fn apply(&self, remote: &mut Remote) {
        remote.host = self.host.clone();
        remote.user = self.user.clone();
        remote.port = self.port;
        remote.host_id = Some(self.id.clone());
    }
}

/// An agent session to start again, resuming its conversation, when worki restarts.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct SavedSession {
    pub id: String,
    pub project_id: String,
    pub worktree_path: PathBuf,
    pub profile_id: String,
    /// Shown as a chat instead of in a terminal.
    #[serde(default)]
    pub chat: bool,
}

/// An agent conversation worki started, and where the agent saved it.
#[derive(Debug, Clone)]
pub struct Conversation {
    pub session_id: String,
    pub project_id: String,
    pub worktree: PathBuf,
    pub profile_id: String,
}

impl From<SavedSession> for Conversation {
    fn from(s: SavedSession) -> Self {
        Self {
            session_id: s.id,
            project_id: s.project_id,
            worktree: s.worktree_path,
            profile_id: s.profile_id,
        }
    }
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ProjectPatch {
    pub name: Option<String>,
    pub worktree_root: Option<PathBuf>,
    pub default_base: Option<String>,
    pub isolation: Option<ProjectIsolation>,
    /// An empty string clears the script.
    pub setup_script: Option<String>,
    /// Only for remote projects: new connection settings.
    pub remote: Option<Remote>,
}

/// Where a snapshot lives: an sbx template, or a Docker, Podman or Apple container image.
#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq, PartialOrd, Ord)]
#[serde(rename_all = "camelCase")]
pub enum SnapshotEngine {
    DockerSandbox,
    Docker,
    Podman,
    AppleContainer,
}

impl SnapshotEngine {
    pub const ALL: [Self; 4] = [
        Self::DockerSandbox,
        Self::Docker,
        Self::Podman,
        Self::AppleContainer,
    ];

    /// An isolation on this engine, to reach its snapshots.
    pub fn isolation(self) -> Isolation {
        match self {
            Self::DockerSandbox => Isolation::DockerSandbox { template: None },
            Self::Docker => Isolation::Docker {
                image: worki_isolation::DEFAULT_CONTAINER_IMAGE.into(),
            },
            Self::Podman => Isolation::Podman {
                image: worki_isolation::DEFAULT_CONTAINER_IMAGE.into(),
            },
            Self::AppleContainer => Isolation::AppleContainer {
                image: worki_isolation::DEFAULT_CONTAINER_IMAGE.into(),
            },
        }
    }

    /// The snapshot new environments of `isolation` start from, if any.
    pub fn snapshot_of(isolation: &Isolation) -> Option<(Self, String)> {
        let custom = |image: &str| image != worki_isolation::DEFAULT_CONTAINER_IMAGE;
        match isolation {
            Isolation::DockerSandbox { template: Some(t) } => {
                Some((Self::DockerSandbox, t.clone()))
            }
            Isolation::Docker { image } if custom(image) => Some((Self::Docker, image.clone())),
            Isolation::Podman { image } if custom(image) => Some((Self::Podman, image.clone())),
            Isolation::AppleContainer { image } if custom(image) => {
                Some((Self::AppleContainer, image.clone()))
            }
            _ => None,
        }
    }
}

/// A saved environment snapshot, with the settings that start new environments from it.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct Snapshot {
    pub engine: SnapshotEngine,
    pub name: String,
    /// Unix seconds, when the engine says.
    pub created: Option<i64>,
    /// Bytes, when the engine says.
    pub size: Option<u64>,
    /// "The default isolation", project names, or "project › worktree".
    pub used_by: Vec<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", tag = "stream", content = "line")]
pub enum LogLine {
    Info(String),
    Stdout(String),
    Stderr(String),
    /// A command worki ran, as a shell line.
    Command(String),
}

/// What a project's containers and sandboxes get besides its worktree, and which other projects'
/// agents may run tasks in it.
#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct ProjectEnvironment {
    /// A folder all the project's worktrees share, for whatever they keep there (a build
    /// cache, say).
    #[serde(default)]
    pub shared_folder: bool,
    #[serde(default)]
    pub claude_files: FilesScope,
    /// Over the global default, field by field.
    #[serde(default)]
    pub resources: worki_isolation::Resources,
    #[serde(default)]
    pub delegation: DelegationAccess,
}

/// Which other projects' agents may run tasks in a project's worktrees. Its own agents always may.
#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq, Eq)]
#[serde(tag = "kind", rename_all = "camelCase")]
pub enum DelegationAccess {
    #[default]
    None,
    All,
    Projects {
        projects: Vec<String>,
    },
}

impl DelegationAccess {
    pub fn lets_in(&self, project_id: &str) -> bool {
        match self {
            Self::None => false,
            Self::All => true,
            Self::Projects { projects } => projects.iter().any(|p| p == project_id),
        }
    }
}

/// Who shares a set of files: the whole project, or each worktree its own.
#[derive(Debug, Clone, Copy, Default, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub enum FilesScope {
    #[default]
    Project,
    Worktree,
}

/// How a project's sessions sign in to its account in containers and sandboxes.
#[derive(Debug, Clone, Copy, Default, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub enum AccountSignIn {
    /// With the account's login, which projects on the account share; nothing else is.
    #[default]
    Folder,
    /// With the account's long-lived token (`claude setup-token`). The token can only run the
    /// model: no Remote Control.
    Token,
    /// Without an account: sessions sign in themselves, and each worktree keeps its Claude Code
    /// folder and that login to itself. Also what projects get when no account is set up.
    Session,
}

/// An agent's login projects can pick. Who it signs in as is read from the login after signing
/// in; it has no email until then.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct Account {
    pub id: String,
    /// The agent's executable. Accounts from before other agents had them are Claude Code's.
    #[serde(default = "claude")]
    pub agent: String,
    #[serde(default)]
    pub email: Option<String>,
    /// Claude Code's plan and organization.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub plan: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub organization: Option<String>,
    /// Who its login was last found to sign in as, when that isn't who it was signed in as
    /// through worki: something replaced the login since.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub signed_in_as: Option<String>,
}

fn claude() -> String {
    CLAUDE.to_owned()
}

/// Claude Code's executable, which names its accounts' agent.
pub const CLAUDE: &str = "claude";

impl Account {
    pub fn new(agent: &str) -> Self {
        Self {
            id: uuid::Uuid::new_v4().simple().to_string()[..12].to_owned(),
            agent: agent.to_owned(),
            email: None,
            plan: None,
            organization: None,
            signed_in_as: None,
        }
    }
}
