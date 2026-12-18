use super::*;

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
