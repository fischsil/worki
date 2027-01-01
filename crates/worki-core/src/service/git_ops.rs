use super::*;
use crate::host::Env;

/// Turns hooks off that are part of a checkout isolated agents work in.
pub(super) async fn hook_env(
    host: &Host,
    checkout: &Path,
    isolation: &Isolation,
) -> Result<Env<'static>> {
    let untrusted = isolation.is_confined() && git::hooks_in_checkout(host, checkout).await?;
    Ok(if untrusted { git::HOOKS_OFF } else { &[] })
}

impl ProjectService {
    pub async fn open_pull_requests(
        &self,
        id: &str,
        only_requested: bool,
    ) -> Result<Vec<OpenPullRequest>> {
        let p = self.store.get_project(id)?;
        if p.is_folder() {
            return Ok(Vec::new());
        }
        github::open_pull_requests(&Host::of(&p), &p.repo_path, only_requested).await
    }

    pub async fn list_branches(&self, id: &str) -> Result<Vec<String>> {
        let p = self.git_project(id)?;
        git::list_branches(&Host::of(&p), &p.repo_path).await
    }

    pub async fn worktree_status(&self, path: &Path) -> Result<WorktreeStatus> {
        git::status(&self.git_host(path)?, path).await
    }

    pub async fn file_diff(
        &self,
        worktree: &Path,
        file: &str,
        base: Option<&str>,
    ) -> Result<String> {
        git::file_diff(&self.git_host(worktree)?, worktree, file, base).await
    }

    pub async fn commit(&self, worktree: &Path, files: &[String], message: &str) -> Result<String> {
        let host = self.git_host(worktree)?;
        let isolated = self.isolated_git(worktree).await?;
        git::commit(&host, isolated.as_ref(), worktree, files, message).await
    }

    /// Git in `worktree`'s isolation, once an agent may have worked there in it.
    async fn isolated_git(&self, worktree: &Path) -> Result<Option<git::IsolatedGit>> {
        let isolation = self.isolation_at(worktree)?;
        if !isolation.is_confined() {
            return Ok(None);
        }
        let project = self.project_at(worktree)?;
        let (backend, ws) = (
            isolation.backend(),
            Self::workspace(&project, Some(worktree)),
        );
        if !blocking(move || backend.may_have_run_in(&ws)).await? {
            return Ok(None);
        }
        let isolation = self.grant_access(&project, Some(worktree)).await?;
        let env = self.secret_env(Some(&project.id), &isolation)?;
        Ok(Some(git::IsolatedGit { isolation, env }))
    }

    fn isolation_at(&self, worktree: &Path) -> Result<Isolation> {
        match self.project_for_path(worktree)? {
            Some(project) => self.isolation_for_worktree(&project, worktree),
            None => Ok(Isolation::None),
        }
    }

    async fn hook_env(&self, host: &Host, worktree: &Path) -> Result<Env<'static>> {
        hook_env(host, worktree, &self.isolation_at(worktree)?).await
    }

    pub async fn branch_log(&self, worktree: &Path, base: Option<&str>) -> Result<Vec<CommitInfo>> {
        git::branch_log(&self.git_host(worktree)?, worktree, base).await
    }

    pub async fn compare_base(&self, worktree: &Path, base: &str) -> Result<String> {
        Ok(git::compare_base(&self.git_host(worktree)?, worktree, base).await)
    }

    /// Changes what a worktree's branch is compared with, rebased onto and merged into.
    pub async fn retarget_branch(&self, worktree: &Path, branch: &str, base: &str) -> Result<()> {
        let host = self.git_host(worktree)?;
        if !git::ref_exists(&host, worktree, base).await {
            return Err(Error::UnknownRef(base.into()));
        }
        git::set_branch_base(&host, worktree, branch, base).await
    }

    pub async fn fetch(&self, worktree: &Path) -> Result<()> {
        git::fetch(&self.git_host(worktree)?, worktree).await
    }

    pub async fn update_from_base(&self, worktree: &Path, base: &str) -> Result<BaseUpdate> {
        let host = self.git_host(worktree)?;
        let base = git::compare_base(&host, worktree, base).await;
        let confined = self.isolation_at(worktree)?.is_confined();
        let autostash = !confined || !git::has_nested(&host, worktree).await?;
        let env = self.hook_env(&host, worktree).await?;
        git::update_from_base(&host, worktree, &base, autostash, env).await
    }

    pub async fn pull_request(&self, worktree: &Path) -> Result<Option<PullRequest>> {
        github::pull_request(&self.git_host(worktree)?, worktree).await
    }

    pub async fn set_pull_request_base(
        &self,
        worktree: &Path,
        number: u64,
        base: &str,
    ) -> Result<()> {
        github::set_pull_request_base(&self.git_host(worktree)?, worktree, number, base).await
    }

    pub async fn create_pull_request(
        &self,
        worktree: &Path,
        base: &str,
        title: &str,
        body: &str,
        draft: bool,
    ) -> Result<PullRequest> {
        let host = self.git_host(worktree)?;
        let env = self.hook_env(&host, worktree).await?;
        github::create_pull_request(&host, worktree, base, title, body, draft, env).await
    }

    pub async fn push(&self, worktree: &Path) -> Result<()> {
        let host = self.git_host(worktree)?;
        let env = self.hook_env(&host, worktree).await?;
        github::push(&host, worktree, env).await
    }

    pub async fn pr_review_comments(&self, worktree: &Path, number: u64) -> Result<Vec<PrComment>> {
        github::review_comments(&self.git_host(worktree)?, worktree, number).await
    }

    pub async fn github_image(&self, worktree: &Path, url: &str) -> Result<String> {
        github::attachment_image(&self.git_host(worktree)?, worktree, url).await
    }

    pub async fn pr_failed_checks(&self, worktree: &Path, number: u64) -> Result<Vec<FailedCheck>> {
        github::failed_checks(&self.git_host(worktree)?, worktree, number).await
    }

    /// Has an agent write the pull request's title and description following `instructions`.
    pub async fn draft_pull_request(
        &self,
        worktree: &Path,
        base: &str,
        instructions: &str,
        writer: &Writer,
    ) -> Result<PrDraft> {
        let context = git::pr_context(&self.git_host(worktree)?, worktree, base).await?;
        let (name, answer) = self
            .write_once(
                worktree,
                writer,
                crate::prompt::fill(instructions, &context, github::DRAFT_ANSWER),
            )
            .await?;
        github::parse_draft(&answer).ok_or_else(|| {
            Error::Isolation(format!("{name} didn't answer with a title and description"))
        })
    }

    /// Has an agent split the uncommitted changes to `files` into commits and write their
    /// messages.
    pub async fn draft_commits(
        &self,
        worktree: &Path,
        files: &[String],
        instructions: &str,
        writer: &Writer,
    ) -> Result<Vec<CommitDraft>> {
        let context = git::commit_context(&self.git_host(worktree)?, worktree, files).await?;
        let (name, answer) = self
            .write_once(
                worktree,
                writer,
                crate::prompt::fill(instructions, &context, git::COMMITS_ANSWER),
            )
            .await?;
        git::parse_commits(&answer, files)
            .ok_or_else(|| Error::Isolation(format!("{name} didn't answer with commits")))
    }

    pub(crate) fn project_at(&self, worktree: &Path) -> Result<Project> {
        self.list_projects()?
            .into_iter()
            .find(|p| p.contains(worktree))
            .ok_or_else(|| Error::ProjectNotFound(worktree.display().to_string()))
    }

    /// Runs the writer once in the worktree's isolation on `prompt`; returns the agent's name
    /// and its answer.
    pub(super) async fn write_once(
        &self,
        worktree: &Path,
        writer: &Writer,
        prompt: String,
    ) -> Result<(String, String)> {
        let project = self.project_at(worktree)?;
        let template = writer
            .command
            .as_deref()
            .map(str::trim)
            .filter(|c| !c.is_empty())
            .unwrap_or(crate::launch::DEFAULT_WRITER_COMMAND);
        let name = template
            .split_whitespace()
            .next()
            .unwrap_or("The agent")
            .to_owned();
        let command = crate::launch::writer_command(template, writer.fork.as_deref());
        let isolation = self.grant_access(&project, Some(worktree)).await?;
        let launch = self
            .worktree_launch(
                &project,
                isolation,
                worktree,
                command,
                false,
                ("WORKI_PROMPT", prompt),
            )
            .await?;
        Ok((name, run_captured(launch).await?))
    }
}
