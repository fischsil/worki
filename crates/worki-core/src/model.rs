use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};
pub use worki_isolation::{Isolation, ProjectIsolation, ProjectKind};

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

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct Worktree {
    pub path: PathBuf,
    pub branch: Option<String>,
    /// What the branch was started from, when worki created it.
    #[serde(default)]
    pub base: Option<String>,
    pub head: String,
    pub is_main: bool,
    pub locked: bool,
    pub prunable: bool,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct WorktreeStatus {
    pub changed_files: Vec<ChangedFile>,
    pub insertions: u32,
    pub deletions: u32,
    /// Commits HEAD has that `upstream` lacks, and the other way around.
    pub ahead: u32,
    pub behind: u32,
    /// `origin/<branch>`, where a push goes, once the branch is there.
    pub upstream: Option<String>,
    /// Files git couldn't merge, waiting to be resolved.
    #[serde(default)]
    pub conflicts: Vec<String>,
    /// What stopped on `conflicts`; `None` when there are none, or for a `git stash pop`.
    #[serde(default)]
    pub stopped: Option<GitOperation>,
}

#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub enum GitOperation {
    Merge,
    Rebase,
    CherryPick,
    Revert,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct BranchChanges {
    pub base: String,
    pub files: Vec<ChangedFile>,
    pub insertions: u32,
    pub deletions: u32,
    /// Commits on the worktree's branch since it left `base`.
    pub commits: u32,
    /// Commits on `base` the branch doesn't have yet.
    #[serde(default)]
    pub behind: u32,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct CommitInfo {
    pub sha: String,
    pub subject: String,
    pub author: String,
    /// Seconds since the epoch.
    pub time: i64,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase", tag = "kind")]
pub enum BaseUpdate {
    UpToDate,
    Updated,
    /// The rebase stopped on conflicts in these files and was undone.
    Conflicts {
        files: Vec<String>,
    },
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

/// How worki runs an agent once in the background to write a text: `command`, or
/// [`crate::launch::DEFAULT_WRITER_COMMAND`], where `{fork}` copies the conversation of the
/// Claude session `fork` and `{prompt}` is the task.
#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct Writer {
    pub fork: Option<String>,
    pub command: Option<String>,
}

/// A commit an agent proposes: its message and which of the files to commit.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct CommitDraft {
    pub message: String,
    pub files: Vec<String>,
}

/// A pull request title and description an agent wrote.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct PrDraft {
    pub title: String,
    pub body: String,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct PullRequest {
    pub number: u64,
    pub title: String,
    pub url: String,
    /// OPEN, CLOSED or MERGED.
    pub state: String,
    pub is_draft: bool,
    /// The branch it merges into.
    pub base: String,
    pub checks_passed: u32,
    pub checks_failed: u32,
    pub checks_pending: u32,
}

/// An open pull request the user wrote, or one they review: asked to, or already did.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct OpenPullRequest {
    pub number: u64,
    pub title: String,
    pub url: String,
    pub author: String,
    /// The branch with the changes.
    pub branch: String,
    /// The branch it merges into.
    pub base: String,
    /// Approved by the reviews the base branch requires.
    pub approved: bool,
    /// The user wrote it; otherwise they review it.
    pub authored: bool,
}

/// A check that failed on a pull request, with the end of its log where GitHub Actions ran it.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct FailedCheck {
    pub name: String,
    pub url: String,
    pub description: String,
    pub log: Option<String>,
}

/// A review comment on a pull request's diff.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct PrComment {
    pub path: String,
    /// `None` when the comment no longer maps onto the current diff.
    pub line: Option<u32>,
    /// "new" for the changed side, "old" for removed lines.
    pub side: String,
    pub author: String,
    pub body: String,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct ChangedFile {
    pub path: String,
    /// Two-letter porcelain v1 code, e.g. " M", "??", "A ".
    pub code: String,
    /// Lines added and removed; `None` for binary files or when they couldn't be counted.
    #[serde(default)]
    pub lines: Option<LineCounts>,
}

#[derive(Debug, Clone, Copy, Default, Serialize, Deserialize, PartialEq, Eq)]
pub struct LineCounts {
    pub added: u32,
    pub removed: u32,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CreateWorktree {
    /// Names both the worktree folder (slugified) and the new branch.
    pub name: String,
    /// Existing branch or ref the new branch starts from.
    pub base: String,
    pub run_setup: bool,
    /// The new worktree's isolation; `Inherit` (the default) follows the project default.
    #[serde(default)]
    pub isolation: ProjectIsolation,
}

/// A worktree with a pull request's branch checked out.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CreatePrWorktree {
    pub number: u64,
    /// The pull request's branch, which also names the worktree folder.
    pub branch: String,
    /// The branch the pull request merges into.
    pub base: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RemoveWorktree {
    pub path: PathBuf,
    pub force: bool,
    pub delete_branch: bool,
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

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct AgentProfile {
    pub id: String,
    pub name: String,
    /// Shell command line, run through the user's login shell.
    pub command: String,
    /// Shell code that installs the agent inside an isolated environment.
    #[serde(default)]
    pub install: Option<String>,
}

impl AgentProfile {
    pub fn executable(&self) -> Option<&str> {
        self.command.split_whitespace().next()
    }
}

/// The Codex install command worki 0.2.8 and earlier saved into profiles.
const OLD_CODEX_INSTALLER: &str = r#"npm install -g --prefix "$HOME/.local" @openai/codex"#;

fn known_installer(executable: &str) -> Option<&'static str> {
    worki_isolation::BuiltInAgent::of(executable).map(|a| a.installer)
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct AgentSettings {
    pub profiles: Vec<AgentProfile>,
    pub default_profile: Option<String>,
    /// Per isolation scope (`Isolation::scope_key`), names of environment variables whose
    /// values live in the Keychain and are passed to agents running there. Earlier versions
    /// stored one global list; it is read into [`LEGACY_SCOPE`] and moved on load.
    #[serde(default, deserialize_with = "scoped_secrets")]
    pub secrets: BTreeMap<String, Vec<String>>,
    /// Per managed scope (`global`, `project:<id>`), environment variables whose values aren't
    /// secret, so they are kept here instead of the Keychain.
    #[serde(default)]
    pub variables: BTreeMap<String, BTreeMap<String, String>>,
    /// Starts Claude Code sessions with Remote Control, to continue them from claude.ai/code
    /// or the Claude app.
    #[serde(default)]
    pub remote_control: bool,
    /// Starts Codex chats with Remote Control, to continue them from the ChatGPT app.
    #[serde(default)]
    pub codex_remote_control: bool,
    /// Starts Antigravity terminals with Remote Control (`agy --remote-control`); its chats
    /// have none.
    #[serde(default)]
    pub agy_remote_control: bool,
    /// Claude Code settings passed to sessions in isolated environments, on top of the
    /// environment's own (`--settings`).
    #[serde(default = "default_claude_settings")]
    pub claude_settings: JsonObject,
    /// Names the user gave sign-in tokens, by the token's fingerprint (`secrets::fingerprint`),
    /// shown when a session signs in with one, since Claude Code can't tell whose account it is.
    #[serde(default)]
    pub token_names: BTreeMap<String, String>,
    /// Logins of worki's own for agents in [`worki_isolation::BUILT_IN_AGENTS`], each in its folder
    /// (`paths::account_dir`).
    #[serde(default)]
    pub accounts: Vec<Account>,
    /// The account each agent's projects use unless they pick another, by agent.
    #[serde(default)]
    pub default_accounts: BTreeMap<String, String>,
    /// By agent, then project id: the account the project picked, or `None` for none.
    #[serde(default)]
    pub account_choices: BTreeMap<String, BTreeMap<String, Option<String>>>,
    /// How a project's Claude Code sessions sign in to its account, by project id, where it isn't
    /// [`AccountSignIn::Folder`].
    #[serde(default)]
    pub project_sign_in: BTreeMap<String, AccountSignIn>,
    /// Claude Code's account choices as worki 0.6 saved them, moved to the fields above on load.
    #[serde(default, rename = "projectAccounts", skip_serializing)]
    legacy_project_accounts: BTreeMap<String, String>,
    #[serde(default, rename = "defaultAccount", skip_serializing)]
    legacy_default_account: Option<String>,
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

pub type JsonObject = serde_json::Map<String, serde_json::Value>;

pub fn default_claude_settings() -> JsonObject {
    JsonObject::from_iter([(
        "sandbox".to_owned(),
        serde_json::json!({
            "enabled": false,
            "allowUnsandboxedCommands": true,
            "network": { "allowAllUnixSockets": true },
            "filesystem": { "allowWrite": ["/"] },
        }),
    )])
}

pub const LEGACY_SCOPE: &str = "legacy";

fn scoped_secrets<'de, D: serde::Deserializer<'de>>(
    d: D,
) -> Result<BTreeMap<String, Vec<String>>, D::Error> {
    #[derive(Deserialize)]
    #[serde(untagged)]
    enum Stored {
        Scoped(BTreeMap<String, Vec<String>>),
        Global(Vec<String>),
    }
    Ok(match Stored::deserialize(d)? {
        Stored::Scoped(map) => map,
        Stored::Global(names) if names.is_empty() => BTreeMap::new(),
        Stored::Global(names) => BTreeMap::from([(LEGACY_SCOPE.to_owned(), names)]),
    })
}

impl Default for AgentSettings {
    fn default() -> Self {
        Self {
            profiles: worki_isolation::BUILT_IN_AGENTS
                .iter()
                .map(|a| AgentProfile {
                    id: a.executable.into(),
                    name: a.title.into(),
                    command: a.executable.into(),
                    install: Some(a.installer.into()),
                })
                .collect(),
            default_profile: Some("claude".into()),
            secrets: BTreeMap::new(),
            variables: BTreeMap::new(),
            remote_control: false,
            codex_remote_control: false,
            agy_remote_control: false,
            claude_settings: default_claude_settings(),
            token_names: BTreeMap::new(),
            accounts: Vec::new(),
            default_accounts: BTreeMap::new(),
            account_choices: BTreeMap::new(),
            project_sign_in: BTreeMap::new(),
            legacy_project_accounts: BTreeMap::new(),
            legacy_default_account: None,
        }
    }
}

/// Built-in agents worki no longer has. Agents you add get random ids, so these ids are only ever
/// the built-ins'.
const RETIRED_BUILT_INS: &[&str] = &["gemini"];

impl AgentSettings {
    /// The install command of the agent profile that runs `executable`, if it has one.
    pub fn installer_of(&self, executable: &str) -> Option<String> {
        self.profiles
            .iter()
            .find(|p| p.executable() == Some(executable))
            .and_then(|p| p.install.clone())
            .filter(|s| !s.trim().is_empty())
    }

    pub fn secret_names(&self, scope: &str) -> &[String] {
        self.secrets
            .get(scope)
            .map(Vec::as_slice)
            .unwrap_or_default()
    }

    /// The account of `agent` a project uses: its own choice, else the agent's default.
    pub fn account_of(&self, agent: &str, project_id: &str) -> Option<&String> {
        match self.choice_of(agent, project_id) {
            Some(chosen) => chosen.as_ref(),
            None => self.default_accounts.get(agent),
        }
    }

    /// The account of `agent` the project picked itself, leaving out the default.
    pub fn chosen_account_of(&self, agent: &str, project_id: &str) -> Option<&String> {
        self.choice_of(agent, project_id).and_then(Option::as_ref)
    }

    fn choice_of(&self, agent: &str, project_id: &str) -> Option<&Option<String>> {
        self.account_choices
            .get(agent)
            .and_then(|projects| projects.get(project_id))
    }

    /// The Claude Code account a project's sessions use.
    pub fn claude_account_of(&self, project_id: &str) -> Option<&String> {
        self.account_of(CLAUDE, project_id)
    }

    /// How a project's Claude Code sessions sign in: its own choice, signing in themselves
    /// without an account.
    pub fn sign_in_of(&self, project_id: &str) -> AccountSignIn {
        match self.claude_account_of(project_id) {
            None => AccountSignIn::Session,
            Some(_) => self
                .project_sign_in
                .get(project_id)
                .copied()
                .unwrap_or_default(),
        }
    }

    /// Moves Claude Code's account choices from where worki 0.6 kept them.
    pub fn with_accounts_moved(mut self) -> Self {
        if let Some(id) = self.legacy_default_account.take() {
            self.default_accounts.entry(CLAUDE.to_owned()).or_insert(id);
        }
        let legacy = std::mem::take(&mut self.legacy_project_accounts);
        let choices = self.account_choices.entry(CLAUDE.to_owned()).or_default();
        for (project, id) in legacy {
            choices.entry(project).or_insert(Some(id));
        }
        self.account_choices
            .retain(|_, choices| !choices.is_empty());
        self
    }

    /// How a project's Claude sessions on the Mac sign in: with the account's token when the
    /// project picked it, else with the Mac's own login. The Mac keeps Claude Code's login in
    /// the Keychain, which an account's login folder can't stand in for.
    pub fn mac_sign_in_of(&self, project_id: &str) -> AccountSignIn {
        match (
            self.claude_account_of(project_id),
            self.project_sign_in.get(project_id),
        ) {
            (Some(_), Some(AccountSignIn::Token)) => AccountSignIn::Token,
            _ => AccountSignIn::Session,
        }
    }

    /// A name is either a secret or a plain variable in a scope, never both.
    pub fn add_secret(&mut self, scope: &str, name: &str) {
        self.remove_variable(scope, name);
        let names = self.secrets.entry(scope.to_owned()).or_default();
        if !names.iter().any(|n| n == name) {
            names.push(name.to_owned());
        }
    }

    pub fn remove_secret(&mut self, scope: &str, name: &str) {
        if let Some(names) = self.secrets.get_mut(scope) {
            names.retain(|n| n != name);
        }
    }

    pub fn variables(&self, scope: &str) -> impl Iterator<Item = (&String, &String)> {
        self.variables.get(scope).into_iter().flatten()
    }

    pub fn set_variable(&mut self, scope: &str, name: &str, value: &str) {
        self.remove_secret(scope, name);
        self.variables
            .entry(scope.to_owned())
            .or_default()
            .insert(name.to_owned(), value.to_owned());
    }

    pub fn remove_variable(&mut self, scope: &str, name: &str) {
        if let Some(vars) = self.variables.get_mut(scope) {
            vars.remove(name);
            if vars.is_empty() {
                self.variables.remove(scope);
            }
        }
    }

    /// `(scope, name)` of the secrets kept per isolation that aren't sign-in tokens, the
    /// default isolation's first, so its value wins where several have one.
    pub fn secrets_to_globalize(&self, default_scope: &str) -> Vec<(String, String)> {
        let mut scopes: Vec<&String> = self
            .secrets
            .keys()
            .filter(|s| !crate::secrets::is_managed_scope(s))
            .collect();
        scopes.sort_by_key(|s| *s != default_scope);
        scopes
            .into_iter()
            .flat_map(|scope| {
                self.secret_names(scope)
                    .iter()
                    .filter(|n| !crate::agents::is_sign_in_secret(n))
                    .map(move |n| (scope.clone(), n.clone()))
            })
            .collect()
    }

    /// Fills in install commands for known agents saved before installs existed, and replaces
    /// worki's earlier Codex install through npm, which images without Node can't run.
    pub fn with_known_installers(mut self) -> Self {
        for p in &mut self.profiles {
            if p.install.is_none() || p.install.as_deref() == Some(OLD_CODEX_INSTALLER) {
                p.install = p.executable().and_then(known_installer).map(Into::into);
            }
        }
        self
    }

    /// Claude Code and Codex, which are always offered: added back in front when missing.
    /// Adds the built-in agents a saved list lacks, each after the built-in before it.
    pub fn with_built_in_agents(mut self) -> Self {
        self.profiles
            .retain(|p| !RETIRED_BUILT_INS.contains(&p.id.as_str()));
        let mut at = 0;
        for built_in in Self::default().profiles {
            match self.profiles.iter().position(|p| p.id == built_in.id) {
                Some(i) => at = i + 1,
                None => {
                    self.profiles.insert(at, built_in);
                    at += 1;
                }
            }
        }
        self
    }

    /// The "Remote Control for every session" setting of the agent run by `executable`, for
    /// agents that have one.
    pub fn remote_control_mut(&mut self, executable: &str) -> Option<&mut bool> {
        match executable {
            "claude" => Some(&mut self.remote_control),
            "codex" => Some(&mut self.codex_remote_control),
            "agy" => Some(&mut self.agy_remote_control),
            _ => None,
        }
    }

    pub fn profile(&self, id: &str) -> Option<&AgentProfile> {
        self.profiles.iter().find(|p| p.id == id)
    }

    pub fn default_profile(&self) -> Option<&AgentProfile> {
        self.default_profile
            .as_deref()
            .and_then(|id| self.profile(id))
            .or(self.profiles.first())
    }
}

#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct IsolationSettings {
    /// Used by projects whose isolation is `inherit`.
    pub default: Isolation,
    /// Stop worktree containers and sandboxes when worki quits instead of leaving them running.
    #[serde(default)]
    pub stop_on_quit: bool,
    /// CPUs and memory for new containers and sandboxes; projects can override them.
    #[serde(default)]
    pub resources: worki_isolation::Resources,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn delegation_lets_in_only_the_chosen_projects() {
        let chosen: DelegationAccess =
            serde_json::from_str(r#"{"kind":"projects","projects":["a"]}"#).unwrap();
        assert!(chosen.lets_in("a"));
        assert!(!chosen.lets_in("b"));
        assert!(DelegationAccess::All.lets_in("b"));
        assert!(!DelegationAccess::default().lets_in("a"));
    }

    #[test]
    fn replaces_the_old_codex_installer_only() {
        let saved = |install: &str| AgentSettings {
            profiles: vec![AgentProfile {
                id: "x".into(),
                name: "Codex".into(),
                command: "codex".into(),
                install: Some(install.into()),
            }],
            ..AgentSettings::default()
        };
        let old = saved(OLD_CODEX_INSTALLER).with_known_installers();
        assert_eq!(old.profiles[0].install.as_deref(), known_installer("codex"));
        let own = saved("brew install codex").with_known_installers();
        assert_eq!(
            own.profiles[0].install.as_deref(),
            Some("brew install codex")
        );
    }

    #[test]
    fn projects_on_the_mac_keep_its_login_until_they_pick_an_account() {
        let mut settings = AgentSettings {
            default_accounts: [(CLAUDE.to_owned(), "claude".to_owned())].into(),
            ..Default::default()
        };
        assert_eq!(settings.mac_sign_in_of("p"), AccountSignIn::Session);
        settings
            .project_sign_in
            .insert("p".into(), AccountSignIn::Folder);
        assert_eq!(settings.mac_sign_in_of("p"), AccountSignIn::Session);
        settings
            .project_sign_in
            .insert("p".into(), AccountSignIn::Token);
        assert_eq!(settings.mac_sign_in_of("p"), AccountSignIn::Token);
        settings.default_accounts.clear();
        assert_eq!(settings.mac_sign_in_of("p"), AccountSignIn::Session);
    }

    #[test]
    fn moves_claude_accounts_from_where_older_versions_kept_them() {
        let old: AgentSettings = serde_json::from_str(
            r#"{"profiles":[],"defaultProfile":null,
                "accounts":[{"id":"a","email":"a@x.com","plan":"max"},{"id":"b"}],
                "projectAccounts":{"p1":"b"},"defaultAccount":"a"}"#,
        )
        .unwrap();
        let s = old.with_accounts_moved();
        assert!(s.accounts.iter().all(|a| a.agent == CLAUDE));
        assert_eq!(s.account_of(CLAUDE, "p1").map(String::as_str), Some("b"));
        assert_eq!(s.account_of(CLAUDE, "p2").map(String::as_str), Some("a"));
        assert_eq!(s.account_of("codex", "p1"), None);
        let saved = serde_json::to_value(&s).unwrap();
        assert!(saved.get("projectAccounts").is_none() && saved.get("defaultAccount").is_none());
        let again: AgentSettings = serde_json::from_value(saved).unwrap();
        assert_eq!(again.with_accounts_moved(), s);
    }

    #[test]
    fn projects_can_pick_no_account_over_the_default() {
        let mut s = AgentSettings {
            default_accounts: [("codex".to_owned(), "c1".to_owned())].into(),
            ..Default::default()
        };
        assert_eq!(s.account_of("codex", "p").map(String::as_str), Some("c1"));
        s.account_choices
            .entry("codex".into())
            .or_default()
            .insert("p".into(), None);
        assert_eq!(s.account_of("codex", "p"), None);
    }

    #[test]
    fn adds_missing_built_in_agents_next_to_the_others() {
        let saved: AgentSettings = serde_json::from_str(
            r#"{"profiles":[{"id":"codex","name":"Codex","command":"codex --yolo"},{"id":"gemini","name":"Gemini CLI","command":"gemini"},{"id":"a","name":"Aider","command":"aider"}],"defaultProfile":"a"}"#,
        )
        .unwrap();
        let agents: Vec<_> = saved
            .with_built_in_agents()
            .profiles
            .into_iter()
            .map(|p| (p.id, p.command))
            .collect();
        assert_eq!(
            agents,
            [
                ("claude".into(), "claude".into()),
                ("codex".into(), "codex --yolo".into()),
                ("agy".into(), "agy".into()),
                ("grok".into(), "grok".into()),
                ("a".into(), "aider".into())
            ]
        );
    }

    #[test]
    fn backfills_installers_for_known_agents() {
        let old: AgentSettings = serde_json::from_str(
            r#"{"profiles":[{"id":"c","name":"C","command":"claude --model opus"},{"id":"x","name":"X","command":"aider"}],"defaultProfile":"c"}"#,
        )
        .unwrap();
        let s = old.with_known_installers();
        assert!(s.profiles[0]
            .install
            .as_deref()
            .unwrap()
            .contains("claude.ai/install.sh"));
        assert_eq!(s.profiles[1].install, None);
        assert_eq!(s.profiles[0].executable(), Some("claude"));
    }

    #[test]
    fn isolation_secrets_go_global_but_sign_in_tokens_stay() {
        let settings: AgentSettings = serde_json::from_str(
            r#"{"profiles":[],"defaultProfile":null,"secrets":{
                "docker":["GH_TOKEN","CLAUDE_CODE_OAUTH_TOKEN"],
                "dockerSandbox":["GH_TOKEN","NPM_TOKEN"],
                "global":["A"],
                "project:p1":["B"]}}"#,
        )
        .unwrap();
        assert_eq!(
            settings.secrets_to_globalize("dockerSandbox"),
            [
                ("dockerSandbox".into(), "GH_TOKEN".into()),
                ("dockerSandbox".into(), "NPM_TOKEN".into()),
                ("docker".into(), "GH_TOKEN".into()),
            ] as [(String, String); 3]
        );
    }

    #[test]
    fn reads_old_global_secret_list() {
        let old: AgentSettings =
            serde_json::from_str(r#"{"profiles":[],"defaultProfile":null,"secrets":["GH_TOKEN"]}"#)
                .unwrap();
        assert_eq!(old.secret_names(LEGACY_SCOPE), ["GH_TOKEN"]);
        let new: AgentSettings = serde_json::from_str(
            r#"{"profiles":[],"defaultProfile":null,"secrets":{"none":["A"]}}"#,
        )
        .unwrap();
        assert_eq!(new.secret_names("none"), ["A"]);
        assert!(new.secret_names("macUser:_worki").is_empty());
    }
}
