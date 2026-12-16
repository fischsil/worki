//! Isolation backends decide *where* an agent process runs: directly as the human user, as a
//! dedicated macOS user, and later in a sandbox profile or micro-VM. Every backend turns the same
//! [`LaunchRequest`] into a concrete [`Launch`], so callers never special-case a mechanism.

#[cfg(unix)]
mod acl;
mod container;
#[cfg_attr(windows, path = "mac_user/unavailable.rs")]
mod mac_user;
mod none;
pub mod os;
pub mod ssh;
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
    account_launch, account_login_dir, agent_login_launch, sandbox_name, AccountRun, Container,
    Engine, CLAUDE_INSTALLER, DEFAULT_CONTAINER_IMAGE, LOGIN_FILE, SANDBOX_KIT,
};
pub use mac_user::MacUser;

pub const DEFAULT_AGENT_USER: &str = "_worki";
pub const AGENT_GROUP: &str = "_worki_agents";
pub use none::{host_which, mac_agent_home, NoIsolation};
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

/// Where worki keeps its own files.
pub(crate) fn data_dir() -> PathBuf {
    dirs::data_dir()
        .unwrap_or_else(|| PathBuf::from("."))
        .join("worki")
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
    /// Unix seconds.
    pub created: Option<i64>,
    /// Bytes.
    pub size: Option<u64>,
}

/// An agent worki knows and offers from the start. In containers worki keeps its folder
/// (settings, history, memory) on the host, the project's or a worktree's own, and its login in
/// an account's login folder, which environments on the account share.
pub struct BuiltInAgent {
    pub executable: &'static str,
    pub title: &'static str,
    /// Installs it where it isn't yet.
    pub installer: &'static str,
    /// The flag that runs it without permission prompts.
    pub skip_permissions: &'static str,
    /// The agent's folder, from the home folder.
    pub dir: &'static str,
    /// Tells environments the agent's folder, and what they were made with.
    pub dir_env: DirEnv,
    /// The login file's name in the login folder.
    pub file: &'static str,
    /// Tells environments the login folder, and what they were made with.
    pub env: &'static str,
    /// Whether the agent keeps its login in its folder, where worki links it to the file in the
    /// login folder, rather than being told the login folder.
    pub links_login: bool,
    /// Signs in in a terminal, leaving the login file where the agent keeps it in the home
    /// folder.
    pub sign_in: &'static str,
    /// How it's made to keep its login in the login file rather than in the system's keyring,
    /// which on the Mac is the user's own.
    pub file_login: Option<FileLogin>,
    /// Whose account the sign-in asks for, when it isn't the agent's maker's.
    pub provider: Option<&'static str>,
    /// Where who the login is can be read.
    pub login_email: LoginEmail,
    /// The variable it takes a sign-in token from, which worki can create for it
    /// (`claude setup-token`).
    pub token_secret: Option<&'static str>,
    /// Where the agent records that it trusts a folder, so worki can answer its question.
    pub trust: Trust,
}

pub enum FileLogin {
    /// A line at the top of the config file in the agent's own folder.
    Config(&'static str),
    /// A variable that, set, does it.
    Env(&'static str),
}

impl BuiltInAgent {
    /// The variable, set to this, that keeps its login in the login file, for agents told so
    /// with one.
    pub fn file_login_env(&self) -> Option<(&'static str, &'static str)> {
        match self.file_login {
            Some(FileLogin::Env(var)) => Some((var, "1")),
            _ => None,
        }
    }
}

/// The variable an agent's folder is given in.
pub enum DirEnv {
    /// One the agent reads.
    Agent(&'static str),
    /// One only worki reads, linking the agent's folder in the home folder to it.
    Linked(&'static str),
}

impl DirEnv {
    pub fn name(&self) -> &'static str {
        match self {
            Self::Agent(name) | Self::Linked(name) => name,
        }
    }
}

/// Where who an agent's login signs in as is.
pub enum LoginEmail {
    /// Asked of the agent (`claude auth status`).
    Asked,
    /// In the ID token of the login file.
    IdToken,
    /// In a field of the login file.
    Field(&'static str),
    /// In a field of the first entry of the login file, an object of logins by scope.
    EntryField(&'static str),
}

pub struct Trust {
    /// Config file, relative to the home directory.
    pub file: &'static str,
    /// The same file in the agent's folder when it's given one elsewhere ([`DirEnv`]).
    pub in_dir: &'static str,
    pub format: TrustFormat,
}

/// How a config file records the folders the agent trusts.
pub enum TrustFormat {
    ClaudeJson,
    CodexToml,
    AntigravityJson,
    GrokToml,
}

impl BuiltInAgent {
    pub fn of(executable: &str) -> Option<&'static BuiltInAgent> {
        BUILT_IN_AGENTS.iter().find(|l| l.executable == executable)
    }

    /// Where the agent keeps its login file from the home folder.
    pub fn link(&self) -> String {
        format!("{}/{}", self.dir, self.file)
    }
}

/// Where Claude Code keeps its login when told (`CLAUDE_SECURESTORAGE_CONFIG_DIR`).
pub const CLAUDE_LOGIN_ENV: &str = "CLAUDE_SECURESTORAGE_CONFIG_DIR";
pub(crate) const CLAUDE_CONFIG_ENV: &str = "CLAUDE_CONFIG_DIR";

/// Claude Code first: environments record what they were made with in this order
/// (`Container::made_with`).
pub const BUILT_IN_AGENTS: &[BuiltInAgent] = &[
    BuiltInAgent {
        executable: "claude",
        title: "Claude Code",
        installer: CLAUDE_INSTALLER,
        skip_permissions: "--dangerously-skip-permissions",
        dir: ".claude",
        dir_env: DirEnv::Agent(CLAUDE_CONFIG_ENV),
        file: ".credentials.json",
        env: CLAUDE_LOGIN_ENV,
        links_login: false,
        sign_in: "claude auth login --claudeai",
        file_login: None,
        provider: None,
        login_email: LoginEmail::Asked,
        token_secret: Some("CLAUDE_CODE_OAUTH_TOKEN"),
        trust: Trust {
            file: ".claude.json",
            in_dir: ".claude.json",
            format: TrustFormat::ClaudeJson,
        },
    },
    BuiltInAgent {
        executable: "codex",
        title: "Codex",
        installer: "curl -fsSL https://chatgpt.com/codex/install.sh | CODEX_NON_INTERACTIVE=1 sh",
        skip_permissions: "--dangerously-bypass-approvals-and-sandbox",
        dir: ".codex",
        dir_env: DirEnv::Agent("CODEX_HOME"),
        file: "auth.json",
        env: "WORKI_CODEX_LOGIN",
        links_login: true,
        sign_in: "codex login --device-auth -c cli_auth_credentials_store=file",
        file_login: Some(FileLogin::Config("cli_auth_credentials_store = \"file\"")),
        provider: Some("ChatGPT"),
        login_email: LoginEmail::IdToken,
        token_secret: None,
        trust: Trust {
            file: ".codex/config.toml",
            in_dir: "config.toml",
            format: TrustFormat::CodexToml,
        },
    },
    BuiltInAgent {
        executable: "agy",
        title: "Antigravity",
        installer: include_str!("agy-install.sh"),
        skip_permissions: "--dangerously-skip-permissions",
        dir: ".gemini/antigravity-cli",
        dir_env: DirEnv::Linked("WORKI_AGY_DIR"),
        file: "antigravity-oauth-token",
        env: "WORKI_AGY_LOGIN",
        links_login: true,
        sign_in: "agy acp --login",
        file_login: Some(FileLogin::Env("AGY_CLI_FORCE_FILE_TOKEN_STORAGE")),
        provider: Some("Google"),
        login_email: LoginEmail::Field("id_token_email"),
        token_secret: None,
        trust: Trust {
            file: ".gemini/antigravity-cli/settings.json",
            in_dir: "settings.json",
            format: TrustFormat::AntigravityJson,
        },
    },
    BuiltInAgent {
        executable: "grok",
        title: "Grok",
        installer: "curl -fsSL https://x.ai/cli/install.sh | bash",
        skip_permissions: "--always-approve",
        dir: ".grok",
        dir_env: DirEnv::Agent("GROK_HOME"),
        file: "auth.json",
        env: "WORKI_GROK_LOGIN",
        links_login: true,
        sign_in: "grok login --device-auth",
        file_login: None,
        provider: Some("xAI"),
        login_email: LoginEmail::EntryField("email"),
        token_secret: None,
        trust: Trust {
            file: ".grok/trusted_folders.toml",
            in_dir: "trusted_folders.toml",
            format: TrustFormat::GrokToml,
        },
    },
];

/// Links the folder of `executable`, an agent that can't be told its folder, to the one the
/// environment has for it, replacing a folder of the environment's own; `None` for other agents.
pub fn link_agent_dir_script(executable: &str) -> Option<String> {
    let login = BuiltInAgent::of(executable)?;
    let DirEnv::Linked(env) = login.dir_env else {
        return None;
    };
    let dir = login.dir;
    let parent = dir.rsplit_once('/').map_or("", |(parent, _)| parent);
    Some(format!(
        "if [ -n \"${{{env}:-}}\" ]; then if [ -d \"$HOME/{dir}\" ] && [ ! -L \"$HOME/{dir}\" ]; then rm -rf \"$HOME/{dir}\"; fi; mkdir -p \"$HOME/{parent}\" && ln -sfn \"${env}\" \"$HOME/{dir}\"; fi"
    ))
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

/// What [`Backend::grant_access`] does with an environment made with other settings than it's
/// asked for now.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum Outdated {
    /// Use it as it is, for work that doesn't depend on them.
    #[default]
    Keep,
    /// Replace it with one made with the new settings; only when nothing runs in it, since
    /// replacing it stops what does.
    Replace,
    /// Refuse to use it: something runs in it, so it can't be replaced, and a session started
    /// in it would run with the old settings.
    Refuse,
}

#[derive(Debug, Clone, Copy, Serialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct Capabilities {
    /// A binary installed on the host can be used inside (same OS).
    pub share_host_install: bool,
    /// An agent's install command can run inside.
    pub install: bool,
}

#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub enum Fix {
    /// One-time privileged setup (e.g. create the user, install an image).
    Provision,
    /// Unprivileged per-environment setup (config files inside the environment).
    Prepare,
    /// Give the environment access to a project's files.
    GrantAccess,
    /// Build the environment's image; long-running, with streamed output (`Backend::build_image`).
    BuildImage,
}

#[derive(Debug, Clone, Serialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct Check {
    pub id: String,
    pub label: String,
    pub ok: bool,
    pub detail: Option<String>,
    pub fix: Option<Fix>,
}

impl Check {
    /// `passed` and `failed` are full sentences for each outcome, so a red check never reads
    /// like a success.
    fn new(id: &str, ok: bool, passed: impl Into<String>, failed: impl Into<String>) -> Self {
        let label = if ok { passed.into() } else { failed.into() };
        Self {
            id: id.into(),
            label,
            ok,
            detail: None,
            fix: None,
        }
    }

    fn detail(mut self, detail: impl Into<String>) -> Self {
        self.detail = Some(detail.into());
        self
    }

    fn fix_if_failed(mut self, fix: Fix) -> Self {
        if !self.ok {
            self.fix = Some(fix);
        }
        self
    }
}

pub trait Backend: Send + Sync {
    fn isolation(&self) -> Isolation;

    /// Turns a request into the process that runs it inside this isolation boundary.
    fn launch(&self, req: &LaunchRequest) -> anyhow::Result<Launch>;

    /// Makes sure the environment can work in `ws`. Cheap when already done; may block.
    fn grant_access(&self, ws: &Workspace) -> anyhow::Result<()>;

    /// Saves the worktree's environment, with everything installed in it, as an image or template
    /// named `tag`, and returns the isolation that creates new environments from it.
    fn save_template(&self, _worktree: &Path, _tag: &str) -> anyhow::Result<Isolation> {
        anyhow::bail!("only container isolations can be saved as a snapshot")
    }

    /// Images or sbx templates on this machine that new environments could start from.
    fn templates(&self) -> anyhow::Result<Vec<String>> {
        Ok(Vec::new())
    }

    /// Like [`Backend::templates`], with when each was created and its size, where the engine
    /// says.
    fn template_details(&self) -> anyhow::Result<Vec<Template>> {
        Ok(self
            .templates()?
            .into_iter()
            .map(|name| Template {
                name,
                created: None,
                size: None,
            })
            .collect())
    }

    /// Removes an image or sbx template named `tag`. The engine refuses while an environment
    /// still runs from it.
    fn delete_template(&self, _tag: &str) -> anyhow::Result<()> {
        anyhow::bail!("only container isolations have snapshots")
    }

    /// What the Agents panel may offer for this isolation.
    fn capabilities(&self) -> Capabilities {
        Capabilities {
            share_host_install: false,
            install: true,
        }
    }

    /// The concrete environments file and install operations apply to. One for a user account;
    /// one per existing sandbox for per-worktree backends.
    fn instances(&self) -> anyhow::Result<Vec<Box<dyn Backend>>> {
        Ok(vec![self.isolation().backend()])
    }

    /// The environment serving `ws`'s worktree, when the backend keeps one per worktree.
    fn instance_for(&self, _ws: &Workspace) -> Option<Box<dyn Backend>> {
        None
    }

    /// Whether `ws` already has its environment (so `grant_access` will not create a new one).
    fn instance_exists(&self, _ws: &Workspace) -> bool {
        true
    }

    /// Whether `ws`'s worktree has its environment but it isn't running.
    fn instance_stopped(&self, _ws: &Workspace) -> bool {
        false
    }

    /// The project in `ws` is being removed from worki; drop everything held for it (all its
    /// worktrees' environments, access grants).
    fn forget_project(&self, _ws: &Workspace) -> anyhow::Result<()> {
        Ok(())
    }

    /// The worktree in `ws` is going away; drop anything held for it (e.g. its sandbox).
    fn release(&self, _ws: &Workspace) -> anyhow::Result<()> {
        Ok(())
    }

    /// worki is quitting; pause what can be resumed later.
    fn shutdown(&self) -> anyhow::Result<()> {
        Ok(())
    }

    /// Whether the environment can run anything right now; the error says what to fix.
    fn ready(&self) -> anyhow::Result<()> {
        Ok(())
    }

    /// Whether the environment itself still exists (e.g. the user account).
    fn exists(&self) -> bool {
        true
    }

    /// Builds the environment's image, passing each output line to `log` as it arrives.
    fn build_image(&self, _log: &mut dyn FnMut(String)) -> anyhow::Result<()> {
        bail!("this isolation has no image to build")
    }

    /// Unprivileged per-environment setup.
    fn prepare(&self) -> anyhow::Result<()> {
        Ok(())
    }

    /// One-time privileged setup; may show a system authentication prompt.
    fn provision(&self) -> anyhow::Result<()> {
        Ok(())
    }

    /// Undoes `provision` and every grant made for `workspaces`; may prompt like `provision`.
    fn remove(&self, _workspaces: &[Workspace]) -> anyhow::Result<()> {
        Ok(())
    }

    /// Health checks of the environment itself, optionally against one project's files.
    fn doctor(&self, ws: Option<&Workspace>) -> Vec<Check>;

    /// Full path of `command` on the environment's login-shell PATH.
    fn which(&self, command: &str) -> Option<String>;

    /// Home directory inside the environment.
    fn home(&self) -> Option<PathBuf>;

    /// Makes an executable installed on the host usable inside the environment as `name`.
    fn share_host_executable(&self, _name: &str, _host_path: &Path) -> anyhow::Result<()> {
        bail!("sharing host executables is not supported by this isolation")
    }

    /// Which of `paths` (relative to the environment's home) can't be written there, e.g. because
    /// the environment provides them read-only.
    fn read_only_home_paths(&self, _paths: &[PathBuf]) -> Vec<PathBuf> {
        Vec::new()
    }

    /// Copies files and directories, given relative to `from_home`, into the environment's home.
    fn copy_home_files(&self, _from_home: &Path, _paths: &[PathBuf]) -> anyhow::Result<()> {
        bail!("copying files is not supported by this isolation")
    }

    fn read_home_file(&self, _path: &Path) -> anyhow::Result<Option<Vec<u8>>> {
        bail!("reading files is not supported by this isolation")
    }

    fn write_home_file(&self, _path: &Path, _data: &[u8]) -> anyhow::Result<()> {
        bail!("writing files is not supported by this isolation")
    }
}

/// Paths handed to backends must stay inside the home they are resolved against.
pub fn ensure_relative(path: &Path) -> anyhow::Result<()> {
    if path.components().all(|c| matches!(c, Component::Normal(_))) && !path.as_os_str().is_empty()
    {
        Ok(())
    } else {
        bail!("not a plain relative path: {}", path.display())
    }
}

pub(crate) fn valid_env_name(name: &str) -> bool {
    !name.is_empty() && name.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'_')
}

pub(crate) fn ensure_valid_env(env: &[(String, String)]) -> anyhow::Result<()> {
    if let Some((bad, _)) = env.iter().find(|(k, _)| !valid_env_name(k)) {
        bail!("invalid environment variable name: {bad}");
    }
    Ok(())
}

pub(crate) fn stderr_text(out: &Output) -> String {
    String::from_utf8_lossy(&out.stderr).trim().to_owned()
}

/// Passes `out` through when the command succeeded, otherwise fails with "`what` failed: stderr".
pub(crate) fn check_output(out: Output, what: &str) -> anyhow::Result<Output> {
    if !out.status.success() {
        bail!("{what} failed: {}", stderr_text(&out));
    }
    Ok(out)
}

/// Script for `read_home_file`: prints the file `$1`, or exits with [`MISSING_FILE`].
pub(crate) const READ_FILE_SCRIPT: &str = r#"if [ -f "$1" ]; then cat "$1"; else exit 3; fi"#;
pub(crate) const MISSING_FILE: i32 = 3;

/// Script for `write_home_file`: writes stdin to `$1`, private to the owner.
pub(crate) const WRITE_FILE_SCRIPT: &str =
    r#"umask 077 && mkdir -p "$(dirname "$1")" && cat > "$1""#;

pub(crate) fn file_contents(out: Output, what: &str) -> anyhow::Result<Option<Vec<u8>>> {
    if out.status.code() == Some(MISSING_FILE) {
        return Ok(None);
    }
    check_output(out, what).map(|o| Some(o.stdout))
}

/// The absolute path a `command -v` run printed last, if it succeeded.
pub(crate) fn command_path(out: &Output) -> Option<String> {
    let path = String::from_utf8_lossy(&out.stdout)
        .lines()
        .last()?
        .trim()
        .to_owned();
    (out.status.success() && path.starts_with('/')).then_some(path)
}

/// The absolute path a successful `$HOME` query printed.
pub(crate) fn home_path(out: &Output) -> Option<PathBuf> {
    let home = String::from_utf8_lossy(&out.stdout).trim().to_owned();
    (out.status.success() && home.starts_with('/')).then(|| home.into())
}

/// Runs `cmd` with stdout and stderr captured, writing `stdin` to it when given.
pub(crate) fn run_with_stdin(cmd: &mut Command, stdin: Option<&[u8]>) -> anyhow::Result<Output> {
    cmd.stdout(Stdio::piped()).stderr(Stdio::piped());
    let Some(input) = stdin else {
        return Ok(cmd.stdin(Stdio::null()).traced().output()?);
    };
    let mut child = cmd.stdin(Stdio::piped()).traced().spawn()?;
    child.stdin.take().context("stdin")?.write_all(input)?;
    Ok(child.wait_with_output()?)
}

/// `tar` writing an archive of `paths` (relative to `from_home`) to stdout, following symlinks
/// and leaving out macOS-only metadata the other side can't restore.
pub(crate) fn pack_home_files(from_home: &Path, paths: &[PathBuf]) -> Command {
    let mut args: Vec<&OsStr> = ["--no-acls", "--no-xattrs"].map(OsStr::new).to_vec();
    if cfg!(target_os = "macos") {
        args.extend(["--no-mac-metadata", "--no-fflags"].map(OsStr::new));
    }
    args.extend(["-h", "-cf", "-", "-C"].map(OsStr::new));
    args.push(from_home.as_os_str());
    args.extend(paths.iter().map(|p| p.as_os_str()));
    os::command(&os::tool("tar"), args)
}

pub fn current_user() -> String {
    ["USER", "USERNAME"]
        .into_iter()
        .find_map(|var| std::env::var(var).ok().filter(|u| !u.is_empty()))
        .or_else(|| {
            os::command(&os::tool("id"), ["-un"])
                .traced()
                .output()
                .ok()
                .map(|o| String::from_utf8_lossy(&o.stdout).trim().to_owned())
        })
        .unwrap_or_default()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn claude_code_comes_first_where_environments_recorded_it_first() {
        assert_eq!(BUILT_IN_AGENTS[0].executable, "claude");
    }

    #[test]
    #[cfg(unix)]
    fn links_agent_folders_the_agent_cant_be_told_in_place_of_its_own() {
        let dir = tempfile::tempdir().unwrap();
        let (home, agy) = (dir.path().join("home"), dir.path().join("agy"));
        let own = home.join(".gemini/antigravity-cli");
        std::fs::create_dir_all(&own).unwrap();
        std::fs::write(own.join("settings.json"), "{}").unwrap();
        std::fs::create_dir_all(&agy).unwrap();
        for _ in 0..2 {
            let status = Command::new("sh")
                .args(["-c", &link_agent_dir_script("agy").unwrap()])
                .env("HOME", &home)
                .env("WORKI_AGY_DIR", &agy)
                .status()
                .unwrap();
            assert!(status.success());
        }
        assert_eq!(std::fs::read_link(&own).unwrap(), agy);
        assert!(!agy.join("antigravity-cli").exists());
        assert!(link_agent_dir_script("codex").is_none());
    }

    #[test]
    fn sandbox_template_is_optional_and_validated() {
        let old: Isolation =
            serde_json::from_str(r#"{"kind":"dockerSandbox","image":"claude"}"#).unwrap();
        assert_eq!(old, Isolation::DockerSandbox { template: None });
        let saved = Isolation::DockerSandbox {
            template: Some("worki-app:20261109-1200".into()),
        };
        assert_eq!(saved.validate().is_ok(), os::DOCKER_SANDBOXES);
        assert!(Isolation::DockerSandbox {
            template: Some("--privileged".into()),
        }
        .validate()
        .is_err());
    }

    #[test]
    fn reads_legacy_run_as_values() {
        let p: ProjectIsolation =
            serde_json::from_str(r#"{"kind":"user","user":"_worki_x"}"#).unwrap();
        assert_eq!(
            p,
            ProjectIsolation::MacUser {
                user: "_worki_x".into()
            }
        );
        let p: ProjectIsolation = serde_json::from_str(r#"{"kind":"me"}"#).unwrap();
        assert_eq!(p, ProjectIsolation::None);
        let p: ProjectIsolation = serde_json::from_str(r#"{"kind":"inherit"}"#).unwrap();
        assert_eq!(
            p.resolve(&Isolation::MacUser {
                user: "_worki".into()
            })
            .label(),
            "_worki"
        );
    }

    #[test]
    fn validates_user_names() {
        if !os::USER_ISOLATION {
            return;
        }
        let user = |u: &str| Isolation::MacUser { user: u.into() };
        assert!(user("_worki").validate().is_ok());
        assert!(user("_worki_my.app-2").validate().is_ok());
        for bad in ["", "-n", "a b", "x;rm", "a,b"] {
            assert!(user(bad).validate().is_err(), "{bad}");
        }
    }

    #[test]
    fn refuses_apple_containers_where_they_cant_run() {
        if os::APPLE_CONTAINERS {
            return;
        }
        assert!(Isolation::AppleContainer {
            image: "alpine:3".into()
        }
        .validate()
        .is_err());
    }

    #[test]
    fn rejects_escaping_paths() {
        assert!(ensure_relative(Path::new(".claude/settings.json")).is_ok());
        for bad in ["", "/etc/passwd", "../x", ".claude/../../x", "./x"] {
            assert!(ensure_relative(Path::new(bad)).is_err(), "{bad}");
        }
    }

    #[test]
    fn validates_container_images() {
        let docker = |i: &str| Isolation::Docker { image: i.into() };
        for ok in ["worki-agent:1", "ghcr.io/org/img:tag", "node@sha256:abc"] {
            assert!(docker(ok).validate().is_ok(), "{ok}");
        }
        for bad in ["", "-it", "img; rm", "img name"] {
            assert!(docker(bad).validate().is_err(), "{bad}");
        }
        let p: ProjectIsolation =
            serde_json::from_str(r#"{"kind":"podman","image":"worki-agent:1"}"#).unwrap();
        assert_eq!(p.resolve(&Isolation::None).scope_key(), "podman");
    }

    #[test]
    fn serializes_tagged() {
        let json = serde_json::to_string(&Isolation::MacUser {
            user: "_worki".into(),
        })
        .unwrap();
        assert_eq!(json, r#"{"kind":"macUser","user":"_worki"}"#);
    }
}
