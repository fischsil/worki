use super::*;

#[derive(Deserialize)]
pub(super) struct CheckRun {
    pub(super) name: String,
    pub(super) bucket: String,
    #[serde(default)]
    pub(super) link: String,
    #[serde(default)]
    pub(super) description: String,
}

/// Lines kept before each error in a failed job's log.
pub(super) const LOG_CONTEXT: usize = 40;
/// Most of a log worki passes on for one check.
pub(super) const MAX_LOG: usize = 6000;

/// The pull request's failed checks. For GitHub Actions jobs, the log around each error, which
/// GitHub serves as soon as the job is done, even while the rest of the run goes on.
pub async fn failed_checks(host: &Host, worktree: &Path, number: u64) -> Result<Vec<FailedCheck>> {
    let number = number.to_string();
    let args = [
        "pr",
        "checks",
        &number,
        "--json",
        "name,bucket,link,description",
    ];
    let out = host.tool_output(worktree, "gh", &args, &[]).await?;
    // `gh pr checks` exits 1 when a check failed and 8 while some are pending.
    if !matches!(out.status.code(), Some(0 | 1 | 8)) {
        return Err(gh_error(&out, &args));
    }
    let mut failed = Vec::new();
    for run in parse_failed_checks(&String::from_utf8_lossy(&out.stdout))? {
        let log = match job_id(&run.link) {
            Some(job) => {
                let path = format!("repos/{{owner}}/{{repo}}/actions/jobs/{job}/logs");
                gh(host, worktree, &["api", "--allow-escape-sequences", &path])
                    .await
                    .ok()
                    .and_then(|log| log_excerpt(&log))
            }
            None => None,
        };
        failed.push(FailedCheck {
            name: run.name,
            url: run.link,
            description: run.description,
            log,
        });
    }
    Ok(failed)
}

pub(super) fn parse_failed_checks(json: &str) -> Result<Vec<CheckRun>> {
    let runs: Vec<CheckRun> = serde_json::from_str(json)?;
    Ok(runs.into_iter().filter(|r| r.bucket == "fail").collect())
}

/// The job id in a GitHub Actions check link (`…/actions/runs/1/job/2`).
pub(super) fn job_id(link: &str) -> Option<&str> {
    let id = link.split("/job/").nth(1)?.split(['/', '?', '#']).next()?;
    (!id.is_empty() && id.bytes().all(|b| b.is_ascii_digit())).then_some(id)
}

/// The lines before the first `##[error]` of a GitHub Actions log, within the step that failed,
/// and the messages of later errors, which mostly follow from it; without timestamps, colours or
/// group markers.
pub(super) fn log_excerpt(log: &str) -> Option<String> {
    let lines: Vec<String> = log
        .trim_start_matches('\u{feff}')
        .lines()
        .map(|line| crate::agents::strip_ansi(strip_timestamp(line)))
        .collect();
    let mut parts = Vec::new();
    let mut step_start = 0;
    for (i, line) in lines.iter().enumerate() {
        if line.starts_with("##[group]Run ") {
            step_start = i + 1;
        }
        let Some(error) = line.strip_prefix("##[error]") else {
            continue;
        };
        let from = if parts.is_empty() {
            step_start.max(i.saturating_sub(LOG_CONTEXT))
        } else {
            i
        };
        let mut part: Vec<&str> = lines[from..i]
            .iter()
            .map(String::as_str)
            .filter(|l| !l.starts_with("##[group]") && !l.starts_with("##[endgroup]"))
            .collect();
        part.push(error);
        parts.push(part.join("\n").trim().to_owned());
    }
    if parts.is_empty() {
        return None;
    }
    let mut text = parts.join("\n…\n");
    if text.len() > MAX_LOG {
        text.truncate(text.floor_char_boundary(MAX_LOG));
        text.push_str("\n…");
    }
    Some(text)
}

/// Drops the `2026-11-12T15:43:05.7525740Z ` GitHub Actions puts before every line.
pub(super) fn strip_timestamp(line: &str) -> &str {
    match line.split_once(' ') {
        Some((stamp, rest)) if stamp.len() > 20 && stamp.ends_with('Z') && stamp.contains('T') => {
            rest
        }
        _ => line,
    }
}
