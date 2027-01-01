//! Isolation backends decide *where* an agent process runs: directly as the human user, as a
//! dedicated macOS user, and later in a sandbox profile or micro-VM. Every backend turns the same
//! [`LaunchRequest`] into a concrete [`Launch`], so callers never special-case a mechanism.

#[cfg(unix)]
mod acl;
mod agents;
mod backend;
mod container;
mod exec;
#[cfg_attr(windows, path = "mac_user/unavailable.rs")]
mod mac_user;
mod none;
pub mod os;
mod protected;
pub mod ssh;
#[cfg(test)]
mod tests;
pub mod trace;
pub mod vault;

use crate::trace::Traced;
use std::collections::BTreeMap;
use std::ffi::OsStr;
use std::io::Write;
use std::path::{Component, Path, PathBuf};
use std::process::{Command, Output, Stdio};

use anyhow::{bail, Context};
use serde::{Deserialize, Serialize};

pub use container::{
    account_launch, account_login_dir, agent_login_launch, sandbox_name, short_image_name,
    AccountRun, Container, Engine, CLAUDE_INSTALLER, DEFAULT_CONTAINER_IMAGE, LOGIN_FILE,
    SANDBOX_KIT,
};
pub use mac_user::MacUser;

pub const DEFAULT_AGENT_USER: &str = "_worki";
pub const AGENT_GROUP: &str = "_worki_agents";
pub use agents::*;
pub use backend::*;
pub use exec::*;
pub use none::{host_which, mac_agent_home, NoIsolation};
pub use protected::ProtectedPath;
pub use ssh::Ssh;

/// A concrete isolation mechanism and its parameters. New mechanisms are new variants.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq, Default)]
#[serde(tag = "kind", rename_all = "camelCase")]
pub enum Isolation {
    #[default]
    #[serde(alias = "me")]
    None,
    #[serde(alias = "user")]
    MacUser { user: String },
    /// A Docker Sandbox (`sbx`) per worktree with sbx's `shell` kit, agents installed on first
    /// use, optionally created from a saved template. Earlier versions chose an agent kit
    /// (`image`), which is ignored now.
    DockerSandbox {
        #[serde(default, skip_serializing_if = "Option::is_none")]
        template: Option<String>,
    },
    /// A Docker container per worktree.
    Docker { image: String },
    /// A Podman container per worktree (in the Podman machine VM).
    Podman { image: String },
    /// An Apple container per worktree, each in its own lightweight VM.
    AppleContainer { image: String },
    /// Another machine reached over SSH; only for projects that live there.
    #[serde(rename_all = "camelCase")]
    Ssh {
        host: String,
        #[serde(default)]
        user: Option<String>,
        #[serde(default)]
        port: Option<u16>,
        #[serde(default)]
        keep_alive: bool,
    },
}

/// What a project's folder is: a git repository with worktrees, or a plain folder that is its own
/// only workspace and has no git data to protect.
#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq, Default)]
#[serde(rename_all = "camelCase")]
pub enum ProjectKind {
    #[default]
    Git,
    Folder,
}

impl ProjectKind {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Git => "git",
            Self::Folder => "folder",
        }
    }

    /// Anything but `git` is a folder, so a kind this version doesn't know never gets git run in it.
    pub fn parse(text: &str) -> Self {
        if text == "git" {
            Self::Git
        } else {
            Self::Folder
        }
    }
}

/// Per-project choice: follow the global default or pick a mechanism.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq, Default)]
#[serde(tag = "kind", rename_all = "camelCase")]
pub enum ProjectIsolation {
    #[default]
    Inherit,
    #[serde(alias = "me")]
    None,
    #[serde(alias = "user")]
    MacUser {
        user: String,
    },
    DockerSandbox {
        #[serde(default, skip_serializing_if = "Option::is_none")]
        template: Option<String>,
    },
    Docker {
        image: String,
    },
    Podman {
        image: String,
    },
    AppleContainer {
        image: String,
    },
}

impl ProjectIsolation {
    pub fn resolve(&self, global: &Isolation) -> Isolation {
        match self {
            Self::Inherit => global.clone(),
            Self::None => Isolation::None,
            Self::MacUser { user } => Isolation::MacUser { user: user.clone() },
            Self::DockerSandbox { template } => Isolation::DockerSandbox {
                template: template.clone(),
            },
            Self::Docker { image } => Isolation::Docker {
                image: image.clone(),
            },
            Self::Podman { image } => Isolation::Podman {
                image: image.clone(),
            },
            Self::AppleContainer { image } => Isolation::AppleContainer {
                image: image.clone(),
            },
        }
    }
}

impl Isolation {
    /// Agents run in an environment worki sets up and confines, not as the user or on an SSH
    /// host.
    pub fn is_confined(&self) -> bool {
        !matches!(self, Self::None | Self::Ssh { .. })
    }

    /// Sessions and chats run in tmux on the host and outlive worki and the connection.
    pub fn keeps_sessions_alive(&self) -> bool {
        matches!(
            self,
            Self::Ssh {
                keep_alive: true,
                ..
            }
        )
    }

    /// Each worktree gets its own container or sandbox, which a snapshot can be saved from and
    /// which can share a Claude Code account's folder.
    pub fn is_container(&self) -> bool {
        matches!(
            self,
            Self::DockerSandbox { .. }
                | Self::Docker { .. }
                | Self::Podman { .. }
                | Self::AppleContainer { .. }
        )
    }

    /// `host`, a path on this computer, as agents in this isolation see it.
    pub fn agent_path(&self, host: &Path) -> PathBuf {
        if self.is_container() {
            container::container_path(host).into()
        } else {
            host.to_path_buf()
        }
    }

    /// Lets Claude Code's Remote Control connect in this isolation; only Docker Sandboxes block it.
    pub fn allow_remote_control(&self) -> anyhow::Result<()> {
        match self {
            Self::DockerSandbox { .. } => container::allow_sbx_remote_control(),
            _ => Ok(()),
        }
    }

    pub fn backend(&self) -> Box<dyn Backend> {
        match self {
            Self::None => Box::new(NoIsolation),
            Self::MacUser { user } => Box::new(MacUser::new(user.clone())),
            Self::DockerSandbox { template } => Box::new(
                Container::new(Engine::Sbx, SANDBOX_KIT.into()).with_template(template.clone()),
            ),
            Self::Docker { image } => Box::new(Container::new(Engine::Docker, image.clone())),
            Self::Podman { image } => Box::new(Container::new(Engine::Podman, image.clone())),
            Self::AppleContainer { image } => {
                Box::new(Container::new(Engine::Apple, image.clone()))
            }
            Self::Ssh { keep_alive, .. } => {
                Box::new(Ssh::new(self.ssh_target().unwrap_or_default(), *keep_alive))
            }
        }
    }

    /// Whether this OS can run the isolation at all.
    pub fn available(&self) -> bool {
        match self {
            Self::AppleContainer { .. } => os::APPLE_CONTAINERS,
            Self::DockerSandbox { .. } => os::DOCKER_SANDBOXES,
            Self::MacUser { .. } => os::USER_ISOLATION,
            _ => true,
        }
    }

    pub fn validate(&self) -> anyhow::Result<()> {
        match self {
            Self::None => Ok(()),
            Self::MacUser { user } => {
                anyhow::ensure!(self.available(), USER_ISOLATION_UNAVAILABLE);
                let valid = !user.is_empty()
                    && user.len() <= 31
                    && !user.starts_with('-')
                    && user
                        .bytes()
                        .all(|b| b.is_ascii_alphanumeric() || b"_.-".contains(&b));
                anyhow::ensure!(valid, "invalid user name: {user}");
                Ok(())
            }
            Self::DockerSandbox { template } => {
                anyhow::ensure!(
                    self.available(),
                    "Docker Sandboxes are not available on this system yet"
                );
                template.as_deref().map_or(Ok(()), validate_image_ref)
            }
            Self::Docker { image } | Self::Podman { image } => validate_image_ref(image),
            Self::AppleContainer { image } => {
                anyhow::ensure!(
                    self.available(),
                    "Apple containers are only available on macOS"
                );
                validate_image_ref(image)
            }
            Self::Ssh { .. } => self.ssh_target().unwrap_or_default().validate(),
        }
    }

    pub fn ssh_target(&self) -> Option<ssh::SshTarget> {
        match self {
            Self::Ssh {
                host, user, port, ..
            } => Some(ssh::SshTarget::new(host.clone(), user.clone(), *port)),
            _ => None,
        }
    }

    /// Stable identifier for things kept per isolation, such as secrets.
    pub fn scope_key(&self) -> String {
        match self {
            Self::None => "none".into(),
            Self::MacUser { user } => format!("macUser:{user}"),
            Self::DockerSandbox { .. } => "dockerSandbox".into(),
            Self::Docker { .. } => "docker".into(),
            Self::Podman { .. } => "podman".into(),
            Self::AppleContainer { .. } => "appleContainer".into(),
            Self::Ssh { .. } => format!("ssh:{}", self.ssh_target().unwrap_or_default().display()),
        }
    }

    pub fn label(&self) -> String {
        match self {
            Self::None => "Me".into(),
            Self::MacUser { user } => user.clone(),
            Self::DockerSandbox { .. } => "Docker (sbx)".into(),
            Self::Docker { .. } => "docker".into(),
            Self::Podman { .. } => "podman".into(),
            Self::AppleContainer { .. } => "apple container".into(),
            Self::Ssh { .. } => self.ssh_target().unwrap_or_default().display(),
        }
    }
}

/// A short, stable hash of `path`, for naming what worki keeps per worktree.
pub(crate) fn fnv1a(path: &Path) -> u64 {
    path.to_string_lossy()
        .bytes()
        .fold(0xcbf29ce484222325, |h, b| {
            (h ^ b as u64).wrapping_mul(0x100000001b3)
        })
}

/// Where worki keeps its own files. Debug builds keep theirs apart, so they run beside a release.
pub fn data_dir() -> PathBuf {
    dirs::data_dir()
        .unwrap_or_else(|| PathBuf::from("."))
        .join(if cfg!(debug_assertions) {
            "worki-dev"
        } else {
            "worki"
        })
}

pub fn validate_image_ref(image: &str) -> anyhow::Result<()> {
    let valid = !image.is_empty()
        && image.len() <= 200
        && !image.starts_with('-')
        && image
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b"._/:@-".contains(&b));
    anyhow::ensure!(valid, "invalid image reference: {image}");
    Ok(())
}

/// What to run, independent of the isolation mechanism.
#[derive(Debug, Clone)]
pub struct LaunchRequest {
    pub cwd: PathBuf,
    /// Shell code to run; `None` starts an interactive shell.
    pub command: Option<String>,
    /// Interactive sessions get `-i` so rc files (PATH tweaks, nvm, …) load like in a terminal.
    pub interactive: bool,
    /// Keeps stdin open without a terminal, for agents worki talks to over a pipe.
    pub stdin: bool,
    pub env: Vec<(String, String)>,
    /// Set for terminal sessions and chats; backends that keep sessions alive on their own name
    /// them by it.
    pub session: Option<SessionMeta>,
}

#[derive(Debug, Clone)]
pub struct SessionMeta {
    pub id: String,
    pub title: String,
    pub profile_id: Option<String>,
}

/// A process ready to spawn.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Launch {
    pub program: String,
    pub args: Vec<String>,
    pub env: Vec<(String, String)>,
    /// Start from an empty environment instead of inheriting the app's.
    pub clear_env: bool,
    pub cwd: PathBuf,
}

impl Launch {
    /// The process to spawn, with its environment set up.
    pub fn command(&self) -> Command {
        let mut cmd = os::command(&self.program, &self.args);
        cmd.current_dir(&self.cwd);
        if self.clear_env {
            cmd.env_clear();
        }
        cmd.envs(self.env.iter().cloned());
        cmd
    }
}

pub const USER_ISOLATION_UNAVAILABLE: &str = "User Isolation is only available on macOS and Linux.";

pub fn main_checkout_refused(checkout: &Path) -> String {
    format!(
        "User Isolation only runs agents in worktrees, not in the main checkout ({}). Create a worktree for this task, or use a container isolation or None for this checkout.",
        checkout.display()
    )
}

/// Where a worktree's `.git` file points: its `gitdir:` line.
pub(crate) fn gitfile_target(gitfile: &str) -> Option<&str> {
    Some(gitfile.strip_prefix("gitdir:")?.trim())
}

/// Whether two paths are the same folder, following symlinks where they resolve.
pub fn same_dir(a: &Path, b: &Path) -> bool {
    match (a.canonicalize(), b.canonicalize()) {
        (Ok(a), Ok(b)) => a == b,
        _ => a == b,
    }
}

/// An image or sbx template on this machine.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Template {
    pub name: String,
    /// The image's id, from sbx.
    pub id: Option<String>,
    /// Unix seconds.
    pub created: Option<i64>,
    /// Bytes.
    pub size: Option<u64>,
}

/// Where a project's shared folder is inside its environments, also in `$WORKI_PROJECT_DIR`.
pub const PROJECT_FOLDER: &str = "/worki/project";

/// What an isolated agent may reach for one project: the repository's git data and, when given,
/// one assigned worktree. `worktree_root` is only used to clean up grants from older versions.
#[derive(Debug, Clone)]
pub struct Workspace {
    pub repo: PathBuf,
    pub kind: ProjectKind,
    pub worktree_root: PathBuf,
    pub worktree: Option<PathBuf>,
    /// Folders of agents in [`BUILT_IN_AGENTS`], by executable: the project's or the worktree's
    /// own, never ones other projects use (containers and sandboxes only).
    pub agent_dirs: BTreeMap<String, PathBuf>,
    /// Login folders of agents in [`BUILT_IN_AGENTS`], by executable: those of the accounts the
    /// project uses, so its environments share their logins and nothing else.
    pub logins: BTreeMap<String, PathBuf>,
    /// A folder all the project's environments share, at [`PROJECT_FOLDER`] inside.
    pub shared_folder: Option<PathBuf>,
    /// CPUs and memory for a new container or sandbox; unset ones are the engine's default.
    pub resources: Resources,
    /// Paths in the worktree your own git runs commands from; read-only for the agent.
    pub protected: Vec<ProtectedPath>,
    /// What to do with an existing environment made with other Claude Code folders, project
    /// folder or resources than `ws` asks for.
    pub outdated: Outdated,
}

impl Workspace {
    pub fn is_folder(&self) -> bool {
        self.kind == ProjectKind::Folder
    }
}

/// CPUs and memory a container or sandbox gets when it's created.
#[derive(Debug, Clone, Copy, Default, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct Resources {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub cpus: Option<u32>,
    /// GiB.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub memory_gb: Option<u32>,
}

impl Resources {
    pub fn validate(&self) -> anyhow::Result<()> {
        if let Some(cpus) = self.cpus {
            anyhow::ensure!((1..=256).contains(&cpus), "CPUs must be between 1 and 256");
        }
        if let Some(gb) = self.memory_gb {
            anyhow::ensure!(
                (1..=1024).contains(&gb),
                "memory must be between 1 and 1024 GB"
            );
        }
        Ok(())
    }

    /// Each field from `self`, else from `fallback`.
    pub fn or(self, fallback: Resources) -> Resources {
        Resources {
            cpus: self.cpus.or(fallback.cpus),
            memory_gb: self.memory_gb.or(fallback.memory_gb),
        }
    }
}
