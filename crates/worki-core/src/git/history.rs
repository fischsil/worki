use super::commands_from::config;
use super::*;

/// Commits `files` (adding, removing or renaming them as they are in the worktree) with
/// `message`, leaving any other changes uncommitted. With `isolated`, git runs there and the host
/// only signs, which needs the user's key. Returns the new commit's id.
pub async fn commit(
    host: &Host,
    isolated: Option<&IsolatedGit>,
    worktree: &Path,
    files: &[String],
    message: &str,
) -> Result<String> {
    if files.is_empty() || message.trim().is_empty() {
        return Err(Error::Git {
            args: "commit".into(),
            stderr: "pick at least one file and write a message".into(),
        });
    }
    if let Some(isolated) = isolated {
        isolated.check_filters(worktree, files).await?;
    }
    let git = |args: Vec<String>| async move {
        let args: Vec<&str> = args.iter().map(String::as_str).collect();
        match isolated {
            Some(isolated) => isolated.git(worktree, &args).await,
            None => host.git(worktree, &args).await,
        }
    };
    let with_files = |args: &[&str], files: &[String]| -> Vec<String> {
        let args = args.iter().map(|a| a.to_string());
        args.chain(files.iter().cloned()).collect()
    };
    let list = ["ls-files", "-z", "--others", "--exclude-standard", "--"];
    let new = host.git(worktree, with_files(&list, files)).await?;
    let new: Vec<String> = new.split_terminator('\0').map(String::from).collect();
    if !new.is_empty() {
        git(with_files(&["add", "--"], &new)).await?;
    }
    git(with_files(
        &["commit", "-q", "-m", message.trim(), "--"],
        files,
    ))
    .await?;
    let sign = ["--type=bool", "--get", "commit.gpgsign"];
    if isolated.is_some() && config(host, worktree, &sign).await?.trim() == "true" {
        let amend = ["commit", "-q", "--amend", "--only", "--no-edit", "-S"];
        host.git_with(worktree, amend, HOOKS_OFF).await?;
    }
    Ok(host
        .git(worktree, ["rev-parse", "HEAD"])
        .await?
        .trim()
        .to_owned())
}

/// Whether a repository nested in `worktree` is in its last commit or staged, so that stashing
/// would run git in it.
pub async fn has_nested(host: &Host, worktree: &Path) -> Result<bool> {
    let (staged, committed) = tokio::try_join!(
        host.git(worktree, ["ls-files", "--stage"]),
        host.git(worktree, ["ls-tree", "-r", "HEAD"])
    )?;
    let mut entries = staged.lines().chain(committed.lines());
    Ok(entries.any(|entry| entry.starts_with("160000 ")))
}

/// The worktree's commits since it left `base`, newest first; without a base, the latest 30.
pub async fn branch_log(
    host: &Host,
    worktree: &Path,
    base: Option<&str>,
) -> Result<Vec<CommitInfo>> {
    let range = match base {
        Some(base) => format!("{}..HEAD", merge_base(host, worktree, base).await?),
        None => "-30".to_owned(),
    };
    let text = host
        .git(
            worktree,
            ["log", "--format=%H%x1f%s%x1f%an%x1f%ct%x1e", &range],
        )
        .await?;
    Ok(parse_log(&text))
}

pub(super) fn parse_log(text: &str) -> Vec<CommitInfo> {
    text.split('\x1e')
        .filter_map(|record| {
            let mut f = record.trim_matches(['\n', '\r']).split('\x1f');
            Some(CommitInfo {
                sha: f.next().filter(|s| !s.is_empty())?.to_owned(),
                subject: f.next()?.to_owned(),
                author: f.next()?.to_owned(),
                time: f.next()?.trim().parse().ok()?,
            })
        })
        .collect()
}

/// What a worktree is compared with and rebased onto: `base` as it was picked, local or remote.
/// When it's gone, such as a branch deleted after its pull request was merged, the default
/// branch, preferring the remote one.
pub async fn compare_base(host: &Host, worktree: &Path, base: &str) -> String {
    if usable_base(host, worktree, base).await {
        return base.to_owned();
    }
    let default = default_base(host, worktree).await;
    let local = default.strip_prefix("origin/").unwrap_or(&default);
    for candidate in [format!("origin/{local}"), local.to_owned()] {
        if usable_base(host, worktree, &candidate).await {
            return candidate;
        }
    }
    base.to_owned()
}

pub(super) async fn usable_base(host: &Host, worktree: &Path, base: &str) -> bool {
    ref_exists(host, worktree, base).await
        && (base.starts_with("origin/") || !upstream_gone(host, worktree, base).await)
}

/// Whether local branch `branch` tracks a remote branch that was deleted.
pub(super) async fn upstream_gone(host: &Host, worktree: &Path, branch: &str) -> bool {
    host.git(
        worktree,
        [
            "for-each-ref",
            "--format=%(upstream:track)",
            &format!("refs/heads/{branch}"),
        ],
    )
    .await
    .is_ok_and(|track| track.trim() == "[gone]")
}

/// Fetches all remotes, dropping branches deleted there.
pub async fn fetch(host: &Host, worktree: &Path) -> Result<()> {
    host.git(
        worktree,
        [
            "fetch",
            "--all",
            "--prune",
            "--quiet",
            "--no-recurse-submodules",
        ],
    )
    .await
    .map(drop)
}

/// Rebases the worktree's branch onto `base` (uncommitted changes are stashed and put back). On
/// conflicts the rebase is undone and the conflicting files are reported. Without `autostash`, git
/// refuses when there are uncommitted changes.
pub async fn update_from_base(
    host: &Host,
    worktree: &Path,
    base: &str,
    autostash: bool,
    env: Env<'_>,
) -> Result<BaseUpdate> {
    let stash = if autostash {
        "--autostash"
    } else {
        "--no-autostash"
    };
    let before = host.git(worktree, ["rev-parse", "HEAD"]).await?;
    let (_, out) = host
        .git_output(worktree, ["rebase", stash, base], env)
        .await?;
    if out.status.success() {
        let after = host.git(worktree, ["rev-parse", "HEAD"]).await?;
        return Ok(if after == before {
            BaseUpdate::UpToDate
        } else {
            BaseUpdate::Updated
        });
    }
    let conflicts = host
        .git(
            worktree,
            ["diff", "--name-only", "--diff-filter=U", SKIP_NESTED, "-z"],
        )
        .await
        .unwrap_or_default();
    host.git_with(worktree, ["rebase", "--abort"], env)
        .await
        .ok();
    let files: Vec<String> = conflicts
        .split('\0')
        .filter(|f| !f.is_empty())
        .map(String::from)
        .collect();
    if files.is_empty() {
        return Err(Error::git(format!("rebase {base}"), &out));
    }
    Ok(BaseUpdate::Conflicts { files })
}
