use std::collections::HashMap;
use std::path::{Path, PathBuf};

use crate::host::{Env, Host};
use crate::model::{
    BaseUpdate, BranchChanges, ChangedFile, CommitDraft, CommitInfo, GitOperation, LineCounts,
    Worktree, WorktreeStatus,
};
use crate::prompt::Part;
use crate::{Error, Result};

mod commands_from;
mod diff;
mod drafts;
mod history;
mod isolated;
mod status;
#[cfg(test)]
mod tests;

pub use commands_from::*;
pub use diff::*;
pub use drafts::*;
pub use history::*;
pub use isolated::*;
pub use status::*;

/// For git that runs as the user in a checkout whose hooks an agent can change.
pub const HOOKS_OFF: Env<'static> = &[
    ("GIT_CONFIG_COUNT", "1"),
    ("GIT_CONFIG_KEY_0", "core.hooksPath"),
    ("GIT_CONFIG_VALUE_0", "/dev/null"),
];

/// Keeps git out of repositories nested in a worktree: an agent can put one there, and git would
/// run commands from its config. `.gitmodules` can't override it, unlike a setting.
pub(crate) const SKIP_NESTED: &str = "--ignore-submodules=dirty";

/// Resolves any path inside a repository or one of its worktrees to the main checkout, or
/// `None` when git reports that `path` is in no repository, or the host has no git to ask. Other
/// failures (no such folder, dubious ownership) are errors, so a repository never passes for a
/// folder.
pub async fn main_checkout(host: &Host, path: &Path) -> Result<Option<PathBuf>> {
    let (args, out) = match host
        .git_output(
            path,
            ["rev-parse", "--path-format=absolute", "--git-common-dir"],
            &[],
        )
        .await
    {
        Err(Error::GitMissing) => return Ok(None),
        result => result?,
    };
    if !out.status.success() {
        let err = Error::git(args.join(" "), &out);
        return match &err {
            Error::Git { stderr, .. } if stderr.contains("not a git repository") => Ok(None),
            _ => Err(err),
        };
    }
    let common = PathBuf::from(String::from_utf8_lossy(&out.stdout).trim());
    match (common.file_name(), common.parent()) {
        (Some(name), Some(parent)) if name == ".git" => Ok(Some(parent.into())),
        _ => Err(Error::NotARepo(path.into())),
    }
}

/// Makes the empty folder `dir` a repository on `main` with an empty first commit, which worktrees
/// need to start from.
pub async fn init(host: &Host, dir: &Path) -> Result<()> {
    let commit = [
        "-c",
        "commit.gpgsign=false",
        "commit",
        "-q",
        "--allow-empty",
        "--no-verify",
        "-m",
        "Initial commit",
    ];
    host.git(dir, ["init", "-q", "-b", "main"]).await?;
    match host.git(dir, commit).await {
        Err(Error::Git { stderr, .. }) if stderr.contains("Please tell me who you are") => {
            Err(Error::NoGitIdentity)
        }
        result => result.map(drop),
    }
}

pub async fn list_worktrees(host: &Host, repo: &Path) -> Result<Vec<Worktree>> {
    let (worktrees, bases, created) = tokio::join!(
        worktrees(host, repo),
        branch_bases(host, repo),
        worktree_creation_times(host, repo)
    );
    let mut worktrees = worktrees?;
    for wt in &mut worktrees {
        wt.base = wt.branch.as_ref().and_then(|b| bases.get(b).cloned());
    }
    sort_newest_first(&mut worktrees, &created);
    Ok(worktrees)
}

/// The repository's worktrees as git lists them, without their bases, in git's order.
pub async fn worktrees(host: &Host, repo: &Path) -> Result<Vec<Worktree>> {
    let listing = host.git(repo, ["worktree", "list", "--porcelain"]).await?;
    Ok(parse_worktree_porcelain(&listing))
}

/// Keeps the main checkout on top, then the newest worktree first.
fn sort_newest_first(worktrees: &mut [Worktree], created: &HashMap<PathBuf, i64>) {
    worktrees.sort_by_key(|wt| {
        (
            !wt.is_main,
            std::cmp::Reverse(created.get(&wt.path).copied().unwrap_or(i64::MIN)),
        )
    });
}

/// When each linked worktree was added, by path. Git writes a worktree's `commondir` file once,
/// when it's added, so its modification time is the creation time.
async fn worktree_creation_times(host: &Host, repo: &Path) -> HashMap<PathBuf, i64> {
    const SCRIPT: &str = r#"common=$(git -C "$1" rev-parse --path-format=absolute --git-common-dir) || exit 1
for d in "$common"/worktrees/*; do
  [ -f "$d/commondir" ] && [ -f "$d/gitdir" ] || continue
  t=$(stat -c %Y "$d/commondir" 2>/dev/null || stat -f %m "$d/commondir") || continue
  printf '%s\t%s\n' "$t" "$(cat "$d/gitdir")"
done"#;
    let Ok(out) = host.sh(SCRIPT, &[&repo.to_string_lossy()]).await else {
        return HashMap::new();
    };
    parse_creation_times(&String::from_utf8_lossy(&out.stdout))
}

fn parse_creation_times(text: &str) -> HashMap<PathBuf, i64> {
    text.lines()
        .filter_map(|line| {
            let (time, gitdir) = line.split_once('\t')?;
            let worktree = Path::new(gitdir.trim()).parent()?;
            Some((worktree.to_path_buf(), time.trim().parse().ok()?))
        })
        .collect()
}

/// Kept in the branch's git config, so it follows the branch when it's renamed and goes away
/// when it's deleted.
const BASE_KEY: &str = "workibase";

/// Records the branch's target: what it was started from, or picked later.
pub async fn set_branch_base(host: &Host, repo: &Path, branch: &str, base: &str) -> Result<()> {
    let key = format!("branch.{branch}.{BASE_KEY}");
    host.git(repo, ["config", "--local", &key, base])
        .await
        .map(drop)
}

/// What each branch was started from, by branch name.
async fn branch_bases(host: &Host, repo: &Path) -> HashMap<String, String> {
    let pattern = format!(r"^branch\..*\.{BASE_KEY}$");
    let out = host
        .git(repo, ["config", "--local", "--get-regexp", &pattern])
        .await
        .unwrap_or_default();
    parse_branch_bases(&out)
}

fn parse_branch_bases(config: &str) -> HashMap<String, String> {
    config
        .lines()
        .filter_map(|line| {
            let (key, base) = line.split_once(' ')?;
            let branch = key
                .strip_prefix("branch.")?
                .strip_suffix(&format!(".{BASE_KEY}"))?;
            Some((branch.to_owned(), base.trim().to_owned()))
        })
        .collect()
}

pub fn parse_worktree_porcelain(text: &str) -> Vec<Worktree> {
    let mut out = Vec::new();
    for block in text.split("\n\n").filter(|b| !b.trim().is_empty()) {
        let mut wt = Worktree {
            path: PathBuf::new(),
            branch: None,
            base: None,
            head: String::new(),
            is_main: out.is_empty(),
            locked: false,
            prunable: false,
        };
        let mut bare = false;
        for line in block.lines() {
            let (key, value) = line.split_once(' ').unwrap_or((line, ""));
            match key {
                "worktree" => wt.path = PathBuf::from(value),
                "HEAD" => wt.head = value.into(),
                "branch" => {
                    wt.branch = Some(value.strip_prefix("refs/heads/").unwrap_or(value).into())
                }
                "bare" => bare = true,
                "locked" => wt.locked = true,
                "prunable" => wt.prunable = true,
                _ => {}
            }
        }
        if !bare {
            out.push(wt);
        }
    }
    out
}

pub async fn default_base(host: &Host, repo: &Path) -> String {
    if let Ok(remote_head) = host
        .git(
            repo,
            ["symbolic-ref", "--short", "refs/remotes/origin/HEAD"],
        )
        .await
    {
        let remote_head = remote_head.trim();
        let local = remote_head.strip_prefix("origin/").unwrap_or(remote_head);
        if branch_exists(host, repo, local).await {
            return local.into();
        }
        return remote_head.into();
    }
    for candidate in ["main", "master"] {
        if branch_exists(host, repo, candidate).await {
            return candidate.into();
        }
    }
    host.git(repo, ["branch", "--show-current"])
        .await
        .map(|s| s.trim().to_owned())
        .ok()
        .filter(|s| !s.is_empty())
        .unwrap_or_else(|| "main".into())
}

pub async fn branch_exists(host: &Host, repo: &Path, branch: &str) -> bool {
    host.git(
        repo,
        [
            "show-ref",
            "--verify",
            "--quiet",
            &format!("refs/heads/{branch}"),
        ],
    )
    .await
    .is_ok()
}

/// Keeps the local branch `branch` on a backup branch when it can't be fast-forwarded to pull
/// request `number` (the pull request was rebased or force-pushed since), so it can be reset to
/// the pull request without losing commits. Returns the backup branch's name.
pub async fn back_up_diverged_pr_branch(
    host: &Host,
    repo: &Path,
    branch: &str,
    number: u64,
) -> Result<Option<String>> {
    if !branch_exists(host, repo, branch).await {
        return Ok(None);
    }
    let local = format!("refs/heads/{branch}");
    let pull = format!("refs/pull/{number}/head");
    if host
        .git(
            repo,
            [
                "fetch",
                "--quiet",
                "--no-recurse-submodules",
                "origin",
                &pull,
            ],
        )
        .await
        .is_err()
    {
        return Ok(None);
    }
    let ancestor = ["merge-base", "--is-ancestor", &local, "FETCH_HEAD"];
    if host.git(repo, ancestor).await.is_ok() {
        return Ok(None);
    }
    let sha = host.git(repo, ["rev-parse", "--short=10", &local]).await?;
    let backup = format!("backup/{branch}-{}", sha.trim());
    if !branch_exists(host, repo, &backup).await {
        host.git(repo, ["branch", &backup, &local]).await?;
    }
    Ok(Some(backup))
}

pub async fn ref_exists(host: &Host, repo: &Path, name: &str) -> bool {
    host.git(
        repo,
        [
            "rev-parse",
            "--verify",
            "--quiet",
            &format!("{name}^{{commit}}"),
        ],
    )
    .await
    .is_ok()
}

pub async fn list_branches(host: &Host, repo: &Path) -> Result<Vec<String>> {
    let out = host
        .git(
            repo,
            [
                "for-each-ref",
                "--sort=-committerdate",
                "--format=%(refname:short)\t%(upstream:track)",
                "refs/heads",
                "refs/remotes",
            ],
        )
        .await?;
    Ok(out
        .lines()
        .filter_map(|line| line.split_once('\t'))
        .filter(|(name, track)| !name.ends_with("/HEAD") && *name != "origin" && *track != "[gone]")
        .map(|(name, _)| name.to_owned())
        .collect())
}

pub async fn add_worktree(
    host: &Host,
    repo: &Path,
    path: &Path,
    new_branch: &str,
    base: &str,
    env: Env<'_>,
) -> Result<()> {
    let path = path.to_string_lossy();
    host.git_with(
        repo,
        [
            "worktree",
            "add",
            "--no-track",
            "-b",
            new_branch,
            &path,
            base,
        ],
        env,
    )
    .await
    .map(drop)
    .map_err(|e| match e {
        Error::Git { stderr, .. } if stderr.contains("is not a valid branch name") => {
            Error::InvalidBranch(new_branch.into())
        }
        e => e,
    })
}

pub async fn add_detached_worktree(
    host: &Host,
    repo: &Path,
    path: &Path,
    env: Env<'_>,
) -> Result<()> {
    let path = path.to_string_lossy();
    host.git_with(repo, ["worktree", "add", "--detach", &path, "HEAD"], env)
        .await
        .map(drop)
}

pub async fn remove_worktree(host: &Host, repo: &Path, path: &Path, force: bool) -> Result<()> {
    let path = path.to_string_lossy();
    let mut args = vec!["worktree", "remove"];
    if force {
        args.push("--force");
    }
    args.push(&path);
    host.git(repo, args).await.map(drop)
}

pub async fn delete_branch(host: &Host, repo: &Path, branch: &str, force: bool) -> Result<()> {
    host.git(repo, ["branch", if force { "-D" } else { "-d" }, branch])
        .await
        .map(drop)
}
