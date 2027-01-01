use super::*;

pub(super) const MAX_DIFF: usize = 30_000;

/// The branch's commits, changed files and diff since it left `base`, for an agent to describe.
pub async fn pr_context(host: &Host, worktree: &Path, base: &str) -> Result<Vec<Part>> {
    let from = merge_base(host, worktree, base).await?;
    let log = host
        .git(
            worktree,
            [
                "log",
                "--format=- %s%n%w(0,2,2)%b",
                &format!("{from}..HEAD"),
            ],
        )
        .await?;
    let stat = host
        .git(worktree, ["diff", "--stat", &from, "HEAD"])
        .await?;
    let diff = host
        .git(worktree, ["diff", "--no-ext-diff", &from, "HEAD"])
        .await?;
    Ok(vec![
        Part {
            name: "commits",
            label: "Commits",
            text: log,
        },
        Part {
            name: "files",
            label: "Changed files",
            text: stat,
        },
        Part {
            name: "diff",
            label: "Diff",
            text: cut_off(diff),
        },
    ])
}

/// The uncommitted changes to `files`, untracked ones included, and the latest commit subjects
/// for their style, for an agent to write a commit message.
pub async fn commit_context(host: &Host, worktree: &Path, files: &[String]) -> Result<Vec<Part>> {
    let log = host
        .git(worktree, ["log", "-10", "--format=- %s"])
        .await
        .unwrap_or_default();
    let mut args = vec![
        "diff",
        "HEAD",
        "--no-ext-diff",
        "--no-color",
        SKIP_NESTED,
        "-M",
        "--",
    ];
    args.extend(files.iter().map(String::as_str));
    let mut diff = host.git(worktree, &args).await?;
    let mut args = vec!["ls-files", "--others", "--exclude-standard", "-z", "--"];
    args.extend(files.iter().map(String::as_str));
    let untracked = host.git(worktree, &args).await?;
    for file in untracked.split('\0').filter(|f| !f.is_empty()) {
        let (_, out) = host
            .git_output(
                worktree,
                &[
                    "diff",
                    "--no-index",
                    "--no-color",
                    "--no-ext-diff",
                    "--",
                    "/dev/null",
                    file,
                ],
                &[],
            )
            .await?;
        diff.push_str(&String::from_utf8_lossy(&out.stdout));
        if diff.len() > MAX_DIFF {
            break;
        }
    }
    Ok(vec![
        Part {
            name: "log",
            label: "Recent commit messages",
            text: log,
        },
        Part {
            name: "files",
            label: "Files to commit",
            text: files.iter().map(|f| format!("{f}\n")).collect(),
        },
        Part {
            name: "diff",
            label: "Changes to commit",
            text: cut_off(diff),
        },
    ])
}

/// How the agent answers with the commits to make, so worki can read them.
pub const COMMITS_ANSWER: &str = r#"Answer with only a JSON array of the commits to make, in order: [{"message": "...", "files": ["path", ...]}], and nothing else. Every file to commit belongs to exactly one commit."#;

/// The commits in an agent's answer, ignoring any text or code fence around the JSON. Only
/// `files` are kept, each in its first commit; files the agent left out join the last commit.
pub fn parse_commits(answer: &str, files: &[String]) -> Option<Vec<CommitDraft>> {
    let json = &answer[answer.find('[')?..=answer.rfind(']')?];
    let drafts: Vec<CommitDraft> = serde_json::from_str(json).ok()?;
    let mut left: Vec<&String> = files.iter().collect();
    let mut commits: Vec<CommitDraft> = drafts
        .into_iter()
        .filter_map(|d| {
            let files: Vec<String> = d
                .files
                .into_iter()
                .filter(|f| match left.iter().position(|l| *l == f) {
                    Some(i) => {
                        left.remove(i);
                        true
                    }
                    None => false,
                })
                .collect();
            let message = d.message.trim().to_owned();
            (!files.is_empty() && !message.is_empty()).then_some(CommitDraft { message, files })
        })
        .collect();
    commits.last_mut()?.files.extend(left.into_iter().cloned());
    Some(commits)
}

pub(super) fn cut_off(mut diff: String) -> String {
    if diff.len() > MAX_DIFF {
        diff.truncate(diff.floor_char_boundary(MAX_DIFF));
        diff.push_str("\n[diff cut off]\n");
    }
    diff
}
