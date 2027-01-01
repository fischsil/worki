use super::*;

pub async fn status(host: &Host, worktree: &Path) -> Result<WorktreeStatus> {
    let porcelain = host
        .git(
            worktree,
            [
                "status",
                "--porcelain=v2",
                "--branch",
                "--untracked-files=all",
                "--no-renames",
                SKIP_NESTED,
                "-z",
            ],
        )
        .await?;
    let mut status = parse_status_v2(&porcelain);
    if !status.conflicts.is_empty() {
        status.stopped = stopped_operation(host, worktree).await;
    }
    drop_sandbox_placeholders(host, worktree, &mut status.changed_files);
    let pushed = status_branch(&porcelain).map(|branch| format!("origin/{branch}"));
    let (totals, counts) = tokio::join!(
        count_lines(host, worktree, "HEAD", false, &mut status.changed_files),
        async {
            match &pushed {
                Some(remote) => ahead_behind(host, worktree, remote).await.ok(),
                None => None,
            }
        }
    );
    if let Ok(totals) = totals {
        (status.insertions, status.deletions) = totals;
    }
    if let Some(counts) = counts {
        (status.ahead, status.behind) = counts;
        status.upstream = pushed;
    }
    Ok(status)
}

pub(super) async fn stopped_operation(host: &Host, worktree: &Path) -> Option<GitOperation> {
    const MARKERS: [(&str, GitOperation); 5] = [
        ("rebase-merge", GitOperation::Rebase),
        ("rebase-apply", GitOperation::Rebase),
        ("MERGE_HEAD", GitOperation::Merge),
        ("CHERRY_PICK_HEAD", GitOperation::CherryPick),
        ("REVERT_HEAD", GitOperation::Revert),
    ];
    let mut args = vec!["rev-parse", "--path-format=absolute"];
    for (marker, _) in MARKERS {
        args.extend(["--git-path", marker]);
    }
    let paths = host.git(worktree, args).await.ok()?;
    for (path, (_, op)) in paths.lines().zip(MARKERS) {
        if host.exists(Path::new(path)).await.unwrap_or(false) {
            return Some(op);
        }
    }
    None
}

/// Leaves out the empty, read-only files Claude Code's sandbox puts in the worktree to protect
/// paths like `.bashrc` or `.claude/skills`, and sometimes leaves behind. Only checked on this
/// machine.
pub(super) fn drop_sandbox_placeholders(
    host: &Host,
    worktree: &Path,
    files: &mut Vec<ChangedFile>,
) {
    if !matches!(host, Host::Local) {
        return;
    }
    files.retain(|f| {
        f.code != "??"
            || !std::fs::metadata(worktree.join(&f.path))
                .is_ok_and(|m| m.is_file() && m.len() == 0 && m.permissions().readonly())
    });
}

pub(super) fn status_branch(porcelain: &str) -> Option<&str> {
    porcelain
        .split('\0')
        .find_map(|t| t.strip_prefix("# branch.head "))
        .filter(|b| *b != "(detached)")
}

/// How many commits HEAD has that `other` doesn't, and the other way around.
pub(super) async fn ahead_behind(host: &Host, worktree: &Path, other: &str) -> Result<(u32, u32)> {
    let out = host
        .git(
            worktree,
            [
                "rev-list",
                "--left-right",
                "--count",
                &format!("HEAD...{other}"),
            ],
        )
        .await?;
    let mut counts = out.split_whitespace().map(|n| n.parse().unwrap_or(0));
    Ok((counts.next().unwrap_or(0), counts.next().unwrap_or(0)))
}

pub fn parse_status_v2(text: &str) -> WorktreeStatus {
    let mut status = WorktreeStatus::default();
    let mut tokens = text.split('\0').filter(|t| !t.is_empty());
    while let Some(entry) = tokens.next() {
        let mut push = |code: &str, path: &str| {
            status.changed_files.push(ChangedFile {
                path: path.into(),
                code: code.replace('.', " "),
                ..ChangedFile::default()
            })
        };
        if let Some(rest) = entry.strip_prefix("1 ") {
            if let Some((xy, path)) = code_and_path(rest, 8) {
                push(xy, path);
            }
        } else if let Some(rest) = entry.strip_prefix("2 ") {
            if let Some((xy, path)) = code_and_path(rest, 9) {
                push(xy, path);
            }
            tokens.next();
        } else if let Some(rest) = entry.strip_prefix("u ") {
            if let Some((xy, path)) = code_and_path(rest, 10) {
                push(xy, path);
                status.conflicts.push(path.into());
            }
        } else if let Some(path) = entry.strip_prefix("? ") {
            push("??", path);
        }
    }
    status
}

/// The `XY` code and the path of a porcelain v2 entry with `fields` space-separated fields, the
/// last being the path (which may itself contain spaces).
pub(super) fn code_and_path(entry: &str, fields: usize) -> Option<(&str, &str)> {
    let mut parts = entry.splitn(fields, ' ');
    let xy = parts.next()?;
    Some((xy, parts.nth(fields - 2)?))
}
