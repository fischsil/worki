use super::*;

/// Largest diff returned to the UI; bigger ones are cut off with a note.
pub(super) const MAX_DIFF_BYTES: usize = 1024 * 1024;

/// Unified diff of one file in a worktree against `HEAD` (staged and unstaged changes), or of an
/// untracked file against nothing. The worktree may be written by an agent, so external diff
/// drivers and text conversion are disabled. The whole file is kept as context so the UI can
/// reveal unchanged lines around the changes.
pub async fn file_diff(
    host: &Host,
    worktree: &Path,
    file: &str,
    base: Option<&str>,
) -> Result<String> {
    let rel = Path::new(file);
    if rel.as_os_str().is_empty()
        || !rel
            .components()
            .all(|c| matches!(c, std::path::Component::Normal(_)))
    {
        return Err(Error::Git {
            args: "diff".into(),
            stderr: format!("not a path inside the worktree: {file}"),
        });
    }
    let from = match base {
        Some(base) => merge_base(host, worktree, base).await?,
        None => "HEAD".to_owned(),
    };
    let tracked = host
        .git(worktree, ["ls-files", "--error-unmatch", "--", file])
        .await
        .is_ok()
        || host
            .git(worktree, ["cat-file", "-e", &format!("{from}:{file}")])
            .await
            .is_ok();
    let args: Vec<&str> = if tracked {
        vec![
            "diff",
            &from,
            "--unified=1000000",
            "--no-color",
            "--no-ext-diff",
            "--no-textconv",
            SKIP_NESTED,
            "-M",
            "--",
            file,
        ]
    } else {
        vec![
            "diff",
            "--no-index",
            "--no-color",
            "--no-ext-diff",
            "--no-textconv",
            "--",
            "/dev/null",
            file,
        ]
    };
    let (_, out) = host.git_output(worktree, &args, &[]).await?;
    // `--no-index` exits 1 when the files differ, which is the expected case here.
    if !out.status.success() && !(out.status.code() == Some(1) && !tracked) {
        return Err(Error::git(args.join(" "), &out));
    }
    let mut text = String::from_utf8_lossy(&out.stdout).into_owned();
    if text.len() > MAX_DIFF_BYTES {
        text.truncate(text.floor_char_boundary(MAX_DIFF_BYTES));
        text.push_str("\n\\ worki: diff truncated (larger than 1 MB)\n");
    }
    Ok(text)
}

pub(super) async fn merge_base(host: &Host, worktree: &Path, base: &str) -> Result<String> {
    Ok(host
        .git(worktree, ["merge-base", "HEAD", base])
        .await?
        .trim()
        .to_owned())
}

/// Everything the worktree changes compared to where it left `base`: its commits plus
/// uncommitted and untracked files.
pub async fn branch_changes(host: &Host, worktree: &Path, base: &str) -> Result<BranchChanges> {
    let from = merge_base(host, worktree, base).await?;
    let names = host
        .git(
            worktree,
            [
                "diff",
                &from,
                "--name-status",
                "-z",
                "-M",
                "--no-ext-diff",
                SKIP_NESTED,
            ],
        )
        .await?;
    let mut files = parse_name_status(&names);
    let untracked = host
        .git(
            worktree,
            ["ls-files", "--others", "--exclude-standard", "-z"],
        )
        .await?;
    files.extend(
        untracked
            .split('\0')
            .filter(|p| !p.is_empty())
            .map(|p| ChangedFile {
                path: p.into(),
                code: "??".into(),
                ..ChangedFile::default()
            }),
    );
    drop_sandbox_placeholders(host, worktree, &mut files);
    let (insertions, deletions) = count_lines(host, worktree, &from, true, &mut files).await?;
    let commits = host
        .git(worktree, ["rev-list", "--count", &format!("{from}..HEAD")])
        .await?
        .trim()
        .parse()
        .unwrap_or(0);
    let behind = host
        .git(worktree, ["rev-list", "--count", &format!("HEAD..{base}")])
        .await?
        .trim()
        .parse()
        .unwrap_or(0);
    Ok(BranchChanges {
        base: base.to_owned(),
        files,
        insertions,
        deletions,
        commits,
        behind,
    })
}

/// Fills in each file's added and removed lines and returns the totals of tracked files (what
/// `git diff --shortstat` reports). New files are only counted on this machine.
pub(super) async fn count_lines(
    host: &Host,
    worktree: &Path,
    from: &str,
    renames: bool,
    files: &mut [ChangedFile],
) -> Result<(u32, u32)> {
    let counts = parse_numstat(
        &host
            .git(
                worktree,
                [
                    "diff",
                    from,
                    "--numstat",
                    "-z",
                    if renames { "-M" } else { "--no-renames" },
                    "--no-ext-diff",
                    SKIP_NESTED,
                ],
            )
            .await?,
    );
    let totals = counts
        .values()
        .flatten()
        .fold((0, 0), |(a, r), c| (a + c.added, r + c.removed));
    let untracked: Vec<PathBuf> = files
        .iter()
        .filter(|f| f.code == "??" && matches!(host, Host::Local))
        .map(|f| worktree.join(&f.path))
        .collect();
    let mut new_lines = tokio::task::spawn_blocking(move || {
        untracked
            .iter()
            .map(|p| untracked_lines(p))
            .collect::<Vec<_>>()
    })
    .await
    .unwrap_or_default()
    .into_iter();
    for file in files {
        file.lines = if file.code != "??" {
            counts.get(&file.path).copied().flatten()
        } else if matches!(host, Host::Local) {
            new_lines.next().flatten()
        } else {
            None
        };
    }
    Ok(totals)
}

/// Lines in a new file, or `None` for binary or very large files.
pub(super) fn untracked_lines(path: &Path) -> Option<LineCounts> {
    const MAX_BYTES: u64 = 4 << 20;
    if std::fs::metadata(path).ok()?.len() > MAX_BYTES {
        return None;
    }
    let bytes = std::fs::read(path).ok()?;
    if bytes.contains(&0) {
        return None;
    }
    let newlines = bytes.iter().filter(|&&b| b == b'\n').count();
    let unterminated = bytes.last().is_some_and(|&b| b != b'\n');
    Some(LineCounts {
        added: (newlines + usize::from(unterminated)) as u32,
        removed: 0,
    })
}

/// `git diff --numstat -z` output by path (the new path for renames); `None` for binary files.
pub fn parse_numstat(text: &str) -> HashMap<String, Option<LineCounts>> {
    let mut counts = HashMap::new();
    let mut tokens = text.split('\0');
    while let Some(entry) = tokens.next() {
        let mut fields = entry.splitn(3, '\t');
        let (Some(added), Some(removed), Some(path)) =
            (fields.next(), fields.next(), fields.next())
        else {
            continue;
        };
        let path = if path.is_empty() {
            tokens.next();
            tokens.next().unwrap_or_default()
        } else {
            path
        };
        let lines = added.parse().ok().zip(removed.parse().ok());
        counts.insert(
            path.to_owned(),
            lines.map(|(added, removed)| LineCounts { added, removed }),
        );
    }
    counts
}

/// `git diff --name-status -z` output; renames and copies report the new path.
pub fn parse_name_status(text: &str) -> Vec<ChangedFile> {
    let mut files = Vec::new();
    let mut tokens = text.split('\0').filter(|t| !t.is_empty());
    while let Some(status) = tokens.next() {
        let letter = &status[..1];
        if matches!(letter, "R" | "C") {
            tokens.next();
        }
        if let Some(path) = tokens.next() {
            files.push(ChangedFile {
                path: path.into(),
                code: format!("{letter} "),
                ..ChangedFile::default()
            });
        }
    }
    files
}
