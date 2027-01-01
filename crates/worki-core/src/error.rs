use std::path::PathBuf;

#[derive(Debug, thiserror::Error)]
pub enum Error {
    #[error("{0} is not a git repository")]
    NotARepo(PathBuf),
    #[error("{0} is a plain folder, not a git repository")]
    NotGit(PathBuf),
    #[error("{0} is not a folder")]
    NotAFolder(PathBuf),
    #[error("{0} holds your home folder; choose a folder inside it")]
    HoldsHome(PathBuf),
    #[error("“{0}” can't be a folder name: use at least one letter from a to z or a digit")]
    InvalidProjectName(String),
    #[error("{0} is not a project in ~/worki, so its files stay on disk")]
    NotInWorkiFolder(PathBuf),
    #[error("git isn't installed; install it and try again")]
    GitMissing,
    #[error("git doesn't know who you are; set your name and email with `git config --global user.name \"…\"` and `git config --global user.email \"…\"`, then try again")]
    NoGitIdentity,
    #[error("project not found: {0}")]
    ProjectNotFound(String),
    #[error("account not found: {0}")]
    AccountNotFound(String),
    #[error("saved SSH host not found: {0}")]
    SshHostNotFound(String),
    #[error("project already added: {0}")]
    ProjectExists(PathBuf),
    #[error("invalid branch name: {0}")]
    InvalidBranch(String),
    #[error("branch {0} already exists")]
    BranchExists(String),
    #[error("unknown base branch: {0}")]
    UnknownRef(String),
    #[error("path already exists: {0}")]
    PathExists(PathBuf),
    #[error("{0} has git settings that git doesn't use yet, so an agent may have left them there. Check the file and delete it, then try again")]
    PlantedGitConfig(PathBuf),
    #[error("files here use the git filter “{0}”, which isn't set up in this worktree's environment. Set it up there, then try again")]
    MissingGitFilter(String),
    #[error("git {args}: {stderr}")]
    Git { args: String, stderr: String },
    #[error("{host}: {message}")]
    Remote { host: String, message: String },
    #[error("command failed with exit code {0:?}")]
    CommandFailed(Option<i32>),
    #[error("no install command for {0}; add one in the Agents settings")]
    NoInstaller(String),
    #[error("{0}")]
    Isolation(String),
    #[error("{0}")]
    GitHub(String),
    #[error("{0}")]
    Account(String),
    #[error("{0}")]
    Job(String),
    #[error("{0}")]
    Definition(String),
    #[error("invalid .worki.toml: {0}")]
    Config(#[from] toml::de::Error),
    #[error(transparent)]
    Db(#[from] rusqlite::Error),
    #[error(transparent)]
    Io(#[from] std::io::Error),
    #[error(transparent)]
    Json(#[from] serde_json::Error),
}

pub type Result<T, E = Error> = std::result::Result<T, E>;

impl Error {
    pub fn isolation(e: anyhow::Error) -> Self {
        Self::Isolation(format!("{e:#}"))
    }

    pub fn git(args: impl Into<String>, out: &std::process::Output) -> Self {
        Self::Git {
            args: args.into(),
            stderr: String::from_utf8_lossy(&out.stderr).trim().to_owned(),
        }
    }
}
