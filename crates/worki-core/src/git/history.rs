use super::*;

/// Commits `files` (adding, removing or renaming them as they are in the worktree) with
/// `message`, leaving any other changes uncommitted. Returns the new commit's id.
pub async fn commit(
    host: &Host,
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
    // A deletion staged already (`git rm`) is in neither the index nor the worktree, so
    // `git add` rejects its path; `git commit -- <path>` still records it.
    let mut known = vec![
        "ls-files",
        "-z",
        "--cached",
        "--others",
        "--exclude-standard",
        "--",
    ];
    known.extend(files.iter().map(String::as_str));
    let known = host.git(worktree, &known).await?;
    let known: Vec<&str> = known.split('\0').filter(|f| !f.is_empty()).collect();
    if !known.is_empty() {
        let mut add = vec!["add", "-A", "--"];
        add.extend(known);
        host.git(worktree, &add).await?;
    }
    let mut commit = vec!["commit", "-q", "-m", message.trim(), "--"];
    commit.extend(files.iter().map(String::as_str));
    host.git(worktree, &commit).await?;
    Ok(host
        .git(worktree, ["rev-parse", "HEAD"])
        .await?
        .trim()
        .to_owned())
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
    host.git(worktree, ["fetch", "--all", "--prune", "--quiet"])
        .await
        .map(drop)
}

/// Rebases the worktree's branch onto `base` (uncommitted changes are stashed and put back). On
/// conflicts the rebase is undone and the conflicting files are reported.
pub async fn update_from_base(host: &Host, worktree: &Path, base: &str) -> Result<BaseUpdate> {
    let before = host.git(worktree, ["rev-parse", "HEAD"]).await?;
    let (_, out) = host
        .git_output(worktree, ["rebase", "--autostash", base])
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
        .git(worktree, ["diff", "--name-only", "--diff-filter=U", "-z"])
        .await
        .unwrap_or_default();
    host.git(worktree, ["rebase", "--abort"]).await.ok();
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
