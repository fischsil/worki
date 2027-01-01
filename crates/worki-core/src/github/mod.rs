//! Pull requests through the GitHub CLI (`gh`), using the user's own `gh auth login`.

use std::path::Path;

use serde::Deserialize;

use crate::git::git_dir;
use crate::host::{Env, Host};
use crate::model::{FailedCheck, OpenPullRequest, PrComment, PrDraft, PullRequest};
use crate::{Error, Result};

mod checks;
mod images;
#[cfg(test)]
mod tests;

pub use checks::*;
pub use images::*;

async fn gh(host: &Host, worktree: &Path, args: &[&str]) -> Result<String> {
    gh_with(host, worktree, args, &[]).await
}

async fn gh_with(host: &Host, worktree: &Path, args: &[&str], env: Env<'_>) -> Result<String> {
    let out = host.tool_output(worktree, "gh", args, env).await?;
    if out.status.success() {
        Ok(String::from_utf8_lossy(&out.stdout).into_owned())
    } else {
        Err(gh_error(&out, args))
    }
}

fn gh_error(out: &std::process::Output, args: &[&str]) -> Error {
    let stderr = String::from_utf8_lossy(&out.stderr).trim().to_owned();
    Error::Git {
        args: format!(
            "gh {}",
            args.iter().take(2).copied().collect::<Vec<_>>().join(" ")
        ),
        stderr: if out.status.code() == Some(127) || stderr.contains("command not found") {
            "the GitHub CLI (gh) isn't installed; install it and run `gh auth login`".into()
        } else {
            stderr
        },
    }
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct PrView {
    number: u64,
    title: String,
    url: String,
    state: String,
    is_draft: bool,
    #[serde(default)]
    base_ref_name: String,
    #[serde(default)]
    status_check_rollup: Vec<Check>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Check {
    #[serde(default)]
    status: Option<String>,
    #[serde(default)]
    conclusion: Option<String>,
    #[serde(default)]
    state: Option<String>,
}

/// The pull request for the worktree's branch, if there is one.
pub async fn pull_request(host: &Host, worktree: &Path) -> Result<Option<PullRequest>> {
    let args = [
        "pr",
        "view",
        "--json",
        "number,title,url,state,isDraft,baseRefName,statusCheckRollup",
    ];
    let out = host.tool_output(worktree, "gh", &args, &[]).await?;
    if !out.status.success() {
        let stderr = String::from_utf8_lossy(&out.stderr);
        if stderr.contains("no pull requests found") {
            return Ok(None);
        }
        return Err(gh_error(&out, &args));
    }
    Ok(Some(parse_pr(&String::from_utf8_lossy(&out.stdout))?))
}

pub fn parse_pr(json: &str) -> Result<PullRequest> {
    let v: PrView = serde_json::from_str(json)?;
    let (mut passed, mut failed, mut pending) = (0, 0, 0);
    for c in &v.status_check_rollup {
        let outcome = c
            .conclusion
            .as_deref()
            .filter(|s| !s.is_empty())
            .or(c.state.as_deref())
            .unwrap_or_default();
        match outcome {
            "SUCCESS" | "NEUTRAL" | "SKIPPED" => passed += 1,
            "FAILURE" | "ERROR" | "CANCELLED" | "TIMED_OUT" | "ACTION_REQUIRED"
            | "STARTUP_FAILURE" => failed += 1,
            _ if c.status.as_deref() == Some("COMPLETED") => passed += 1,
            _ => pending += 1,
        }
    }
    Ok(PullRequest {
        number: v.number,
        title: v.title,
        url: v.url,
        state: v.state,
        is_draft: v.is_draft,
        base: v.base_ref_name,
        checks_passed: passed,
        checks_failed: failed,
        checks_pending: pending,
    })
}

const OPEN_PR_FIELDS: &str = "number,title,url,author,headRefName,baseRefName,reviewDecision";

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct ListedPr {
    number: u64,
    title: String,
    url: String,
    #[serde(default)]
    author: Option<ApiUser>,
    head_ref_name: String,
    base_ref_name: String,
    #[serde(default)]
    review_decision: Option<String>,
}

/// Open pull requests in the repository that the user wrote, was asked to review or reviewed
/// already (GitHub drops the request once the review is in), newest first. With
/// `only_requested`, the ones to review are only those whose review is requested from the user
/// themself, not from one of their teams, and not yet given.
pub async fn open_pull_requests(
    host: &Host,
    repo: &Path,
    only_requested: bool,
) -> Result<Vec<OpenPullRequest>> {
    let list = |filter: &'static [&'static str]| async move {
        let mut args = vec![
            "pr",
            "list",
            "--state",
            "open",
            "--limit",
            "50",
            "--json",
            OPEN_PR_FIELDS,
        ];
        args.extend_from_slice(filter);
        gh(host, repo, &args).await
    };
    if only_requested {
        let (authored, requested) = tokio::join!(
            list(&["--author", "@me"]),
            list(&["--search", "user-review-requested:@me"])
        );
        return merge_open_prs(&authored?, &[&requested?]);
    }
    let (authored, requested, reviewed) = tokio::join!(
        list(&["--author", "@me"]),
        list(&["--search", "review-requested:@me"]),
        list(&["--search", "reviewed-by:@me"])
    );
    merge_open_prs(&authored?, &[&requested?, &reviewed?])
}

fn merge_open_prs(authored: &str, reviewing: &[&str]) -> Result<Vec<OpenPullRequest>> {
    let convert = |pr: ListedPr, authored: bool| OpenPullRequest {
        number: pr.number,
        title: pr.title,
        url: pr.url,
        author: pr.author.map(|u| u.login).unwrap_or_default(),
        branch: pr.head_ref_name,
        base: pr.base_ref_name,
        approved: pr.review_decision.as_deref() == Some("APPROVED"),
        authored,
    };
    let mut all: Vec<OpenPullRequest> = serde_json::from_str::<Vec<ListedPr>>(authored)?
        .into_iter()
        .map(|pr| convert(pr, true))
        .collect();
    for json in reviewing {
        for pr in serde_json::from_str::<Vec<ListedPr>>(json)? {
            if !all.iter().any(|p| p.number == pr.number) {
                all.push(convert(pr, false));
            }
        }
    }
    all.sort_by_key(|p| std::cmp::Reverse(p.number));
    Ok(all)
}

/// Checks out the pull request's branch in `worktree`, from a fork too, tracking its remote branch.
/// With `reset`, a local branch of that name is reset to the pull request rather than
/// fast-forwarded.
pub async fn checkout_pull_request(
    host: &Host,
    worktree: &Path,
    number: u64,
    reset: bool,
    env: Env<'_>,
) -> Result<()> {
    let number = number.to_string();
    let mut args = vec!["pr", "checkout", &number];
    if reset {
        args.push("--force");
    }
    gh_with(host, worktree, &args, env).await.map(drop)
}

/// Makes the pull request merge into `base`.
pub async fn set_pull_request_base(
    host: &Host,
    worktree: &Path,
    number: u64,
    base: &str,
) -> Result<()> {
    gh(
        host,
        worktree,
        &["pr", "edit", &number.to_string(), "--base", base],
    )
    .await
    .map(drop)
}

/// Pushes the worktree's branch to `origin` and opens a pull request against `base`.
pub async fn create_pull_request(
    host: &Host,
    worktree: &Path,
    base: &str,
    title: &str,
    body: &str,
    draft: bool,
    env: Env<'_>,
) -> Result<PullRequest> {
    push(host, worktree, env).await?;
    let mut args = vec![
        "pr", "create", "--base", base, "--title", title, "--body", body,
    ];
    if draft {
        args.push("--draft");
    }
    // `gh` runs `git status` to count uncommitted changes, which enters nested repositories. In the
    // git folder that fails and gh goes on without the count.
    gh(host, &git_dir(host, worktree).await?, &args).await?;
    pull_request(host, worktree)
        .await?
        .ok_or_else(|| Error::Git {
            args: "gh pr create".into(),
            stderr: "the pull request was created but can't be found".into(),
        })
}

/// Pushes the worktree's branch to `origin`. A rebased branch replaces the one there, but only
/// when the commits there are ones this branch was rebased from, not ones pushed since.
pub async fn push(host: &Host, worktree: &Path, env: Env<'_>) -> Result<()> {
    host.git_with(
        worktree,
        [
            "push",
            "--force-with-lease",
            "--force-if-includes",
            "-u",
            "origin",
            "HEAD",
        ],
        env,
    )
    .await
    .map(drop)
}

const REVIEW_THREADS: &str =
    "query($owner: String!, $repo: String!, $number: Int!, $endCursor: String) {
  repository(owner: $owner, name: $repo) {
    pullRequest(number: $number) {
      reviewThreads(first: 100, after: $endCursor) {
        pageInfo { hasNextPage endCursor }
        nodes {
          isResolved
          path
          line
          diffSide
          comments(first: 100) { nodes { body author { login } } }
        }
      }
    }
  }
}";

#[derive(Deserialize)]
struct ThreadsPage {
    data: ThreadsData,
}

#[derive(Deserialize)]
struct ThreadsData {
    repository: ThreadsRepo,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct ThreadsRepo {
    pull_request: ThreadsPr,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct ThreadsPr {
    review_threads: Nodes<ApiThread>,
}

#[derive(Deserialize)]
struct Nodes<T> {
    nodes: Vec<T>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct ApiThread {
    is_resolved: bool,
    path: String,
    #[serde(default)]
    line: Option<u32>,
    #[serde(default)]
    diff_side: Option<String>,
    comments: Nodes<ApiComment>,
}

#[derive(Deserialize)]
struct ApiComment {
    body: String,
    #[serde(default)]
    author: Option<ApiUser>,
}

#[derive(Deserialize)]
struct ApiUser {
    login: String,
}

/// Review comments on the pull request's diff, leaving out resolved threads.
pub async fn review_comments(host: &Host, worktree: &Path, number: u64) -> Result<Vec<PrComment>> {
    let number = format!("number={number}");
    let query = format!("query={REVIEW_THREADS}");
    let json = gh(
        host,
        worktree,
        &[
            "api",
            "graphql",
            "--paginate",
            "--slurp",
            "-F",
            "owner={owner}",
            "-F",
            "repo={repo}",
            "-F",
            &number,
            "-f",
            &query,
        ],
    )
    .await?;
    parse_comments(&json)
}

pub fn parse_comments(json: &str) -> Result<Vec<PrComment>> {
    let pages: Vec<ThreadsPage> = serde_json::from_str(json)?;
    Ok(pages
        .into_iter()
        .flat_map(|p| p.data.repository.pull_request.review_threads.nodes)
        .filter(|t| !t.is_resolved)
        .flat_map(|t| {
            let side = if t.diff_side.as_deref() == Some("LEFT") {
                "old"
            } else {
                "new"
            };
            t.comments.nodes.into_iter().map(move |c| PrComment {
                path: t.path.clone(),
                line: t.line,
                side: side.into(),
                author: c.author.map(|u| u.login).unwrap_or_default(),
                body: c.body,
            })
        })
        .collect())
}

/// How the agent answers with a pull request title and description, so worki can read them.
pub const DRAFT_ANSWER: &str =
    r#"Answer with only a JSON object {"title": "...", "body": "..."} and nothing else."#;

/// The JSON object in an agent's answer, ignoring any text or code fence around it.
pub fn parse_draft(answer: &str) -> Option<PrDraft> {
    let json = &answer[answer.find('{')?..=answer.rfind('}')?];
    let draft: PrDraft = serde_json::from_str(json).ok()?;
    let title = draft.title.trim();
    (!title.is_empty()).then(|| PrDraft {
        title: title.to_owned(),
        body: draft.body.trim().to_owned(),
    })
}
