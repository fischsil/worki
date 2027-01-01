use super::git_ops::hook_env;
use super::*;

impl ProjectService {
    pub async fn setup_scripts(&self, id: &str) -> Result<SetupScripts> {
        let p = self.store.get_project(id)?;
        Ok(SetupScripts {
            repo_file: RepoConfig::load(&Host::of(&p), &p.repo_path)
                .await?
                .and_then(|c| c.worktree.setup),
            project: p.setup_script,
        })
    }

    pub async fn list_worktrees(&self, id: &str) -> Result<Vec<Worktree>> {
        let p = self.store.get_project(id)?;
        if p.is_folder() {
            return Ok(vec![Worktree {
                path: p.repo_path,
                branch: None,
                base: None,
                head: String::new(),
                is_main: true,
                locked: false,
                prunable: false,
            }]);
        }
        git::list_worktrees(&Host::of(&p), &p.repo_path).await
    }

    pub async fn run_snippet(
        &self,
        project_id: &str,
        worktree: &Path,
        snippet: &str,
        log: impl Fn(LogLine) + Send + Sync + Clone + 'static,
        stop: &Notify,
    ) -> Result<Option<i32>> {
        let project = self.store.get_project(project_id)?;
        let isolation = tokio::select! {
            isolation = self.grant_access(&project, Some(worktree)) => isolation?,
            () = stop.notified() => return Ok(None),
        };
        let snippet = ("WORKI_SNIPPET", snippet.to_owned());
        let launch = self
            .worktree_launch(
                &project,
                isolation,
                worktree,
                SNIPPET_WRAPPER.into(),
                true,
                snippet,
            )
            .await?;
        run_streamed(launch, log, stop.notified()).await
    }

    pub(super) async fn worktree_launch(
        &self,
        project: &Project,
        isolation: Isolation,
        worktree: &Path,
        command: String,
        stdin: bool,
        (name, value): (&str, String),
    ) -> Result<Launch> {
        let mut env = self.secret_env(Some(&project.id), &isolation)?;
        env.push((name.into(), value));
        let req = LaunchRequest {
            cwd: worktree.to_path_buf(),
            command: Some(command),
            interactive: false,
            stdin,
            env,
            session: None,
        };
        blocking(move || isolation.backend().launch(&req)).await
    }

    pub async fn branch_changes(&self, worktree: &Path, base: &str) -> Result<BranchChanges> {
        git::branch_changes(&self.git_host(worktree)?, worktree, base).await
    }

    pub async fn create_worktree(
        &self,
        id: &str,
        req: CreateWorktree,
        log: impl Fn(LogLine) + Send + Sync + Clone + 'static,
    ) -> Result<CreatedWorktree> {
        let project = self.git_project(id)?;
        let host = &Host::of(&project);
        let repo = &project.repo_path;
        let branch = &paths::branch_name(&req.name);
        let base = req.base.trim();
        if git::branch_exists(host, repo, branch).await {
            return Err(Error::BranchExists(branch.into()));
        }
        if !git::ref_exists(host, repo, base).await {
            return Err(Error::UnknownRef(base.into()));
        }

        let path = Self::new_worktree_path(&project, &req.name);
        if host.exists(&path).await? {
            return Err(Error::PathExists(path));
        }
        host.create_dir_all(&project.worktree_root).await?;

        log(LogLine::Info(format!(
            "Creating worktree {} on new branch {branch} from {base}",
            path.display()
        )));
        let isolation = self.isolation_with_choice(&project, &req.isolation)?;
        let env = hook_env(host, repo, &isolation).await?;
        git::add_worktree(host, repo, &path, branch, base, env).await?;
        git::set_branch_base(host, repo, branch, base).await?;

        let worktree = Worktree {
            base: Some(base.to_owned()),
            ..find_worktree(host, repo, &path).await?
        };
        if req.isolation != ProjectIsolation::Inherit {
            self.set_worktree_choice(&worktree.path, req.isolation)?;
        }
        self.prepare_worktree(&project, worktree, req.run_setup, log)
            .await
    }

    /// Creates a worktree with the pull request's branch checked out, starting from what's
    /// pushed, and compares it with the branch the pull request merges into.
    pub async fn create_pr_worktree(
        &self,
        id: &str,
        req: CreatePrWorktree,
        log: impl Fn(LogLine) + Send + Sync + Clone + 'static,
    ) -> Result<CreatedWorktree> {
        let project = self.git_project(id)?;
        let host = &Host::of(&project);
        let repo = &project.repo_path;
        let path = Self::new_worktree_path(&project, &req.branch);
        if host.exists(&path).await? {
            return Err(Error::PathExists(path));
        }
        host.create_dir_all(&project.worktree_root).await?;

        log(LogLine::Info(format!(
            "Creating worktree {} for pull request #{} ({})",
            path.display(),
            req.number,
            req.branch
        )));
        let backup = git::back_up_diverged_pr_branch(host, repo, &req.branch, req.number).await?;
        if let Some(backup) = &backup {
            log(LogLine::Info(format!(
                "The pull request was rebased since you last had {0}: your {0} is kept on {backup} \
                 and reset to the pull request",
                req.branch
            )));
        }
        let env = hook_env(host, repo, &self.isolation_for(&project)?).await?;
        git::add_detached_worktree(host, repo, &path, env).await?;
        if let Err(e) =
            github::checkout_pull_request(host, &path, req.number, backup.is_some(), env).await
        {
            git::remove_worktree(host, repo, &path, true).await.ok();
            return Err(e);
        }
        let worktree = find_worktree(host, repo, &path).await?;
        let branch = worktree.branch.clone().ok_or_else(|| Error::Git {
            args: "gh pr checkout".into(),
            stderr: "the pull request's branch wasn't checked out".into(),
        })?;
        let remote_base = format!("origin/{}", req.base);
        let base = if git::ref_exists(host, repo, &remote_base).await {
            remote_base
        } else {
            req.base
        };
        git::set_branch_base(host, repo, &branch, &base).await?;
        let worktree = Worktree {
            base: Some(base),
            ..worktree
        };
        self.prepare_worktree(&project, worktree, true, log).await
    }

    /// Gives a new worktree's isolation access to it and runs the setup script.
    pub(super) async fn prepare_worktree(
        &self,
        project: &Project,
        worktree: Worktree,
        run_setup: bool,
        log: impl Fn(LogLine) + Send + Sync + Clone + 'static,
    ) -> Result<CreatedWorktree> {
        let id = &project.id;
        let repo = &project.repo_path;
        self.forget_sessions_in(&worktree.path)?;
        let isolation = self.isolation_for_worktree(project, &worktree.path)?;
        if isolation != Isolation::None {
            log(LogLine::Info(format!(
                "Giving {} access to this worktree…",
                isolation.label()
            )));
            self.grant_access(project, Some(&worktree.path)).await?;
        }
        let mut setup_error = None;
        if run_setup {
            if let Some(script) = self.setup_scripts(id).await?.effective() {
                log(LogLine::Info(format!(
                    "Running setup script as {}…",
                    isolation.label()
                )));
                let mut env = vec![
                    ("WORKI_ROOT_PATH".to_string(), path_key(repo)),
                    ("WORKI_WORKTREE_PATH".to_string(), path_key(&worktree.path)),
                    (
                        "WORKI_BRANCH".to_string(),
                        worktree.branch.clone().unwrap_or_default(),
                    ),
                ];
                env.extend(self.secret_env(Some(id), &isolation)?);
                if let Err(e) =
                    run_script(&isolation, &worktree.path, script, env, log.clone()).await
                {
                    log(LogLine::Stderr(e.to_string()));
                    setup_error = Some(e.to_string());
                }
            }
        }
        log(LogLine::Info("Done.".into()));
        Ok(CreatedWorktree {
            worktree,
            setup_error,
        })
    }

    pub async fn remove_worktree(&self, id: &str, req: RemoveWorktree) -> Result<()> {
        let project = self.git_project(id)?;
        let host = &Host::of(&project);
        let repo = &project.repo_path;
        let wt = find_worktree(host, repo, &req.path).await?;
        if wt.is_main {
            return Err(Error::Git {
                args: "worktree remove".into(),
                stderr: "the main checkout cannot be removed".into(),
            });
        }
        let isolation = self.isolation_for_worktree(&project, &wt.path)?;
        let ws = Self::workspace(&project, Some(&wt.path));
        let local = !host.is_remote();
        blocking(move || {
            if isolation != Isolation::None {
                isolation.backend().release(&ws)?;
            }
            if local {
                for warning in worki_isolation::Container::release_everywhere(&ws) {
                    tracing::warn!(
                        "cleaning up {}: {warning}",
                        ws.worktree.as_deref().unwrap_or(&ws.repo).display()
                    );
                }
            }
            Ok(())
        })
        .await?;
        git::remove_worktree(host, repo, &wt.path, req.force).await?;
        self.forget_sessions_in(&wt.path)?;
        self.forget_sessions_in(&req.path)?;
        self.set_worktree_choice(&wt.path, ProjectIsolation::Inherit)?;
        let own = paths::worktree_dir(id, &wt.path);
        if own.exists() {
            std::fs::remove_dir_all(&own)?;
        }
        if let (true, Some(branch)) = (req.delete_branch, wt.branch.as_deref()) {
            git::delete_branch(host, repo, branch, req.force).await?;
        }
        Ok(())
    }

    /// Removes the containers and sandboxes of worktrees and projects deleted outside worki, and
    /// returns their names.
    pub async fn release_missing_worktrees(&self) -> Result<Vec<String>> {
        let projects = self.list_projects()?;
        blocking(move || {
            let (removed, problems) =
                worki_isolation::Container::release_missing(|path| deleted(path, &projects));
            for problem in problems {
                tracing::warn!("removing leftover environments: {problem}");
            }
            Ok(removed)
        })
        .await
    }

    pub(super) fn forget_missing_worktrees(&self) -> Result<()> {
        let projects = self.list_projects()?;
        let mut choices = self.worktree_choices()?;
        let before = choices.len();
        choices.retain(|path, _| !deleted(Path::new(path), &projects));
        if choices.len() != before {
            self.save_worktree_choices(&choices)?;
        }
        Ok(())
    }
}

/// Whether the worktree at `path` is gone for good. A missing parent folder means a drive that
/// isn't mounted, say, and a project worki still lists may come back.
fn deleted(path: &Path, projects: &[Project]) -> bool {
    let kept = projects
        .iter()
        .any(|p| p.repo_path == path || (p.remote.is_some() && p.contains(path)));
    !kept && !path.exists() && path.parent().is_some_and(Path::exists)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_a_worktree_removed_from_an_existing_folder_is_deleted() {
        let tmp = tempfile::tempdir().unwrap();
        let project = Project {
            repo_path: tmp.path().join("app"),
            ..crate::store::tests::project("p", "")
        };
        let projects = [project];
        assert!(deleted(&tmp.path().join("w"), &projects));
        assert!(!deleted(tmp.path(), &projects));
        assert!(!deleted(&tmp.path().join("app"), &projects));
        assert!(!deleted(&tmp.path().join("unmounted/w"), &projects));
    }
}
