use super::*;

impl ProjectService {
    /// Runs the cleanup script in the worktree's container, then saves the container as an image
    /// or sbx template named `tag`. With `use_for_project` the project creates new worktree
    /// environments from it.
    pub async fn save_environment_template(
        &self,
        project_id: &str,
        worktree: &Path,
        tag: &str,
        use_for_project: bool,
        log: impl Fn(LogLine) + Send + Sync + Clone + 'static,
    ) -> Result<Project> {
        let project = self.store.get_project(project_id)?;
        let isolation = self.isolation_for_worktree(&project, worktree)?;
        if !isolation.is_container() {
            return Err(Error::Isolation(
                "only container isolations can be saved as a snapshot".into(),
            ));
        }
        let cleanup = self.snapshot_cleanup()?;
        if !cleanup.trim().is_empty() {
            log(LogLine::Info("Running the cleanup script…".into()));
            self.grant_access(&project, Some(worktree)).await?;
            let script = format!("cd ~ || exit 1\n{cleanup}");
            run_script(&isolation, worktree, &script, Vec::new(), log.clone())
                .await
                .map_err(|e| Error::Isolation(format!("the cleanup script failed: {e}")))?;
        }
        log(LogLine::Info(
            "Saving the worktree's environment as an image…".into(),
        ));
        let backend = isolation.backend();
        let worktree = worktree.to_path_buf();
        let tag = tag.trim().to_owned();
        let saved = blocking(move || backend.save_template(&worktree, &tag)).await?;
        if let Some(snapshot) = SnapshotEngine::snapshot_of(&saved) {
            let mut recorded: Vec<(SnapshotEngine, String)> = self.setting(SNAPSHOTS_KEY)?;
            if !recorded.contains(&snapshot) {
                recorded.push(snapshot);
                self.store.set_setting(SNAPSHOTS_KEY, &recorded)?;
            }
        }
        if !use_for_project {
            return Ok(project);
        }
        let isolation = match saved {
            Isolation::DockerSandbox { template } => ProjectIsolation::DockerSandbox { template },
            Isolation::Docker { image } => ProjectIsolation::Docker { image },
            Isolation::Podman { image } => ProjectIsolation::Podman { image },
            Isolation::AppleContainer { image } => ProjectIsolation::AppleContainer { image },
            other => {
                return Err(Error::Isolation(format!(
                    "{} can't be a project default",
                    other.label()
                )))
            }
        };
        self.update_project(
            project_id,
            ProjectPatch {
                isolation: Some(isolation),
                ..Default::default()
            },
        )
    }

    pub async fn environment_templates(&self, isolation: Isolation) -> Result<Vec<String>> {
        blocking(move || isolation.backend().templates()).await
    }

    /// Snapshots on this machine: ones worki saved or named `worki-…`, and ones a setting starts
    /// environments from, newest first. Engines that aren't running are left out.
    pub async fn snapshots(&self) -> Result<Vec<Snapshot>> {
        let users = self.snapshot_users()?;
        let recorded: Vec<(SnapshotEngine, String)> = self.setting(SNAPSHOTS_KEY)?;
        let found = blocking(|| {
            Ok(SnapshotEngine::ALL
                .into_iter()
                .flat_map(|engine| {
                    let templates = engine
                        .isolation()
                        .backend()
                        .template_details()
                        .unwrap_or_default();
                    templates.into_iter().map(move |t| (engine, t))
                })
                .collect::<Vec<_>>())
        })
        .await?;
        let mut snapshots: Vec<Snapshot> = found
            .into_iter()
            .filter(|(engine, t)| {
                let key = (*engine, t.name.clone());
                (t.name.starts_with("worki-") && t.name != worki_isolation::DEFAULT_CONTAINER_IMAGE)
                    || recorded.contains(&key)
                    || users.iter().any(|(used, _)| *used == key)
            })
            .map(|(engine, t)| Snapshot {
                used_by: users
                    .iter()
                    .filter(|((e, n), _)| *e == engine && *n == t.name)
                    .map(|(_, by)| by.clone())
                    .collect(),
                engine,
                name: t.name,
                created: t.created,
                size: t.size,
            })
            .collect();
        snapshots
            .sort_by(|a, b| (b.created, &b.name, b.engine).cmp(&(a.created, &a.name, a.engine)));
        snapshots.dedup_by(|a, b| a.engine == b.engine && a.name == b.name);
        Ok(snapshots)
    }

    /// Removes a snapshot no setting starts environments from anymore.
    pub async fn delete_snapshot(&self, engine: SnapshotEngine, name: &str) -> Result<()> {
        let key = (engine, name.to_owned());
        let users: Vec<String> = self
            .snapshot_users()?
            .into_iter()
            .filter(|(used, _)| *used == key)
            .map(|(_, by)| by)
            .collect();
        if !users.is_empty() {
            return Err(Error::Isolation(format!(
                "{name} is still used by {}; pick another isolation there first",
                users.join(", ")
            )));
        }
        let tag = name.to_owned();
        blocking(move || engine.isolation().backend().delete_template(&tag)).await?;
        let mut recorded: Vec<(SnapshotEngine, String)> = self.setting(SNAPSHOTS_KEY)?;
        recorded.retain(|r| *r != key);
        self.store.set_setting(SNAPSHOTS_KEY, &recorded)
    }

    /// Every setting that starts new environments from a snapshot, with who it belongs to.
    pub(super) fn snapshot_users(&self) -> Result<Vec<((SnapshotEngine, String), String)>> {
        let global = self.isolation_settings()?.default;
        let projects: Vec<Project> = self
            .list_projects()?
            .into_iter()
            .filter(|p| p.remote.is_none())
            .collect();
        let mut users = Vec::new();
        users.extend(
            SnapshotEngine::snapshot_of(&global).map(|s| (s, "The default isolation".to_owned())),
        );
        for p in &projects {
            if p.isolation != ProjectIsolation::Inherit {
                users.extend(
                    SnapshotEngine::snapshot_of(&p.isolation.resolve(&global))
                        .map(|s| (s, p.name.clone())),
                );
            }
        }
        for (path, choice) in self.worktree_choices()? {
            let path = Path::new(&path);
            let Some(project) = projects.iter().find(|p| p.contains(path)) else {
                continue;
            };
            if choice != ProjectIsolation::Inherit {
                let worktree = path
                    .file_name()
                    .map(|n| n.to_string_lossy().into_owned())
                    .unwrap_or_default();
                users.extend(
                    SnapshotEngine::snapshot_of(&choice.resolve(&global))
                        .map(|s| (s, format!("{} › {worktree}", project.name))),
                );
            }
        }
        Ok(users)
    }

    /// Isolation a worktree runs in: its own choice, else the project default, else the global
    /// default. Remote projects always use their SSH connection.
    pub fn isolation_for_worktree(&self, project: &Project, worktree: &Path) -> Result<Isolation> {
        if project.remote.is_some() {
            return self.isolation_for(project);
        }
        match self.worktree_isolation_choice(worktree)? {
            ProjectIsolation::Inherit => self.isolation_for(project),
            choice => Ok(choice.resolve(&self.isolation_settings()?.default)),
        }
    }

    /// Changes a worktree's isolation. The environment of the old isolation (e.g. its container)
    /// is removed; the next session sets up the new one.
    pub async fn set_worktree_isolation(
        &self,
        project_id: &str,
        worktree: &Path,
        choice: ProjectIsolation,
    ) -> Result<Isolation> {
        let project = self.store.get_project(project_id)?;
        choice
            .resolve(&Isolation::None)
            .validate()
            .map_err(Error::isolation)?;
        let old = self.isolation_for_worktree(&project, worktree)?;
        self.set_worktree_choice(worktree, choice)?;
        let new = self.isolation_for_worktree(&project, worktree)?;
        if old != new && old != Isolation::None {
            let ws = Self::workspace(&project, Some(worktree));
            let released = blocking(move || {
                let backend = old.backend();
                backend.ready()?;
                backend.release(&ws)
            })
            .await;
            if let Err(e) = released {
                tracing::warn!(
                    "removing the old environment of {}: {e}",
                    worktree.display()
                );
            }
        }
        Ok(new)
    }

    /// The host a worktree or repository path belongs to, from the projects that contain it.
    pub fn host_for_path(&self, path: &Path) -> Result<Host> {
        Ok(self
            .project_for_path(path)?
            .map_or(Host::Local, |p| Host::of(&p)))
    }

    /// The project `path` belongs to: the one with the deepest folder holding it, a remote one
    /// when a local and a remote project share a path.
    pub(super) fn project_for_path(&self, path: &Path) -> Result<Option<Project>> {
        Ok(self
            .list_projects()?
            .into_iter()
            .filter(|p| p.contains(path))
            .max_by_key(|p| (p.repo_path.components().count(), p.remote.is_some())))
    }

    /// `path` resolved, when it can be a plain-folder project: in no repository, even one git
    /// rejects or a host without git can't see, and not the home folder or a folder holding it,
    /// which every isolation would then open up.
    pub(super) async fn plain_folder(&self, host: &Host, path: &Path) -> Result<PathBuf> {
        let out = host
            .sh(PLAIN_FOLDER_SCRIPT, &[&path.to_string_lossy()])
            .await?;
        let text = String::from_utf8_lossy(&out.stdout);
        let mut lines = text.lines().map(|line| match host {
            Host::Local => PathBuf::from(worki_isolation::os::native_path(line)),
            Host::Ssh(_) => PathBuf::from(line),
        });
        let (folder, home) = (lines.next(), lines.next());
        match (out.status.code(), folder, home) {
            (Some(0), Some(folder), Some(home)) if home.starts_with(&folder) => {
                Err(Error::HoldsHome(folder))
            }
            (Some(0), Some(folder), Some(_)) => Ok(folder),
            (Some(3), Some(folder), _) => Err(Error::NotARepo(folder)),
            _ => Err(Error::NotAFolder(path.into())),
        }
    }

    /// The host to run git on for `path`. Plain-folder projects never run git: an agent there
    /// may have written a `.git` with hooks or `core.fsmonitor` that git would run as the user.
    pub(super) fn git_host(&self, path: &Path) -> Result<Host> {
        match self.project_for_path(path)? {
            Some(p) if p.is_folder() => Err(Error::NotGit(p.repo_path)),
            Some(p) => Ok(Host::of(&p)),
            None => Ok(Host::Local),
        }
    }

    pub(super) fn git_project(&self, id: &str) -> Result<Project> {
        let p = self.store.get_project(id)?;
        if p.is_folder() {
            return Err(Error::NotGit(p.repo_path));
        }
        Ok(p)
    }

    /// Where [`Self::create_worktree`] puts a new worktree named `name`.
    pub fn new_worktree_path(project: &Project, name: &str) -> PathBuf {
        paths::worktree_path(&project.worktree_root, &paths::branch_name(name))
    }

    pub fn workspace(project: &Project, worktree: Option<&Path>) -> Workspace {
        Workspace {
            repo: project.repo_path.clone(),
            kind: project.kind,
            worktree_root: project.worktree_root.clone(),
            worktree: worktree.map(Path::to_path_buf),
            agent_dirs: Default::default(),
            logins: Default::default(),
            shared_folder: None,
            resources: Default::default(),
            outdated: Outdated::Keep,
        }
    }

    /// Gives the project's isolated environment access to `worktree` (and the git data it
    /// needs), nothing else. Blocking work runs off the async runtime.
    pub async fn grant_access(
        &self,
        project: &Project,
        worktree: Option<&Path>,
    ) -> Result<Isolation> {
        Ok(self
            .grant_access_with(project, worktree, Outdated::Keep)
            .await?
            .0)
    }

    /// [`Self::grant_access`], with `outdated` saying what to do when the worktree's environment
    /// was made with other Claude Code folders or project folder than it gets now. Returns the
    /// Claude Code folders sessions there use.
    pub async fn grant_access_with(
        &self,
        project: &Project,
        worktree: Option<&Path>,
        outdated: Outdated,
    ) -> Result<(Isolation, Option<ClaudeHome>)> {
        let isolation = match worktree {
            Some(w) => self.isolation_for_worktree(project, w)?,
            None => self.isolation_for(project)?,
        };
        let mut home = None;
        if isolation != Isolation::None || Self::on_mac(project, &isolation) {
            let backend = isolation.backend();
            let settings = self.agent_settings()?;
            let environment = self.project_environment(&project.id)?;
            home = self.claude_home(project, worktree, &isolation, &settings, &environment)?;
            let shared_folder = (isolation.is_container() && environment.shared_folder)
                .then(|| paths::project_shared_dir(&project.id));
            let resources = if isolation.is_container() {
                environment
                    .resources
                    .or(self.isolation_settings()?.resources)
            } else {
                Resources::default()
            };
            if let Some(dir) = &shared_folder {
                std::fs::create_dir_all(dir)?;
            }
            let mut ws = Workspace {
                outdated,
                shared_folder,
                resources,
                ..Self::workspace(project, worktree)
            };
            if let Some(home) = &home {
                ws.agent_dirs.insert(CLAUDE.to_owned(), home.dir.clone());
                ws.logins
                    .extend(home.login_dir.clone().map(|l| (CLAUDE.to_owned(), l)));
            }
            let (project, isolation) = (project.clone(), isolation.clone());
            blocking(move || {
                Self::add_linked_agent_homes(
                    &project,
                    &isolation,
                    &settings,
                    environment.claude_files,
                    &mut ws,
                )?;
                let confined = isolation != Isolation::None;
                if let Some(worktree) = ws.worktree.as_ref().filter(|_| confined) {
                    let repo = isolation.agent_path(&ws.repo);
                    let worktree = isolation.agent_path(worktree);
                    for (agent, dir) in &ws.agent_dirs {
                        agents::trust_in_agent_dir(agent, dir, &repo, &worktree)?;
                    }
                }
                backend.grant_access(&ws)
            })
            .await?;
        }
        Ok((isolation, home))
    }

    /// Every distinct isolation in use: the global default, project defaults and worktree choices.
    pub fn isolations_in_use(&self) -> Result<Vec<Isolation>> {
        let global = self.isolation_settings()?.default;
        let mut all = vec![global.clone()];
        let project_defaults = self
            .list_projects()?
            .iter()
            .map(|p| self.isolation_for(p))
            .collect::<Result<Vec<_>>>()?;
        push_unique(&mut all, project_defaults);
        let choices = self.worktree_choices()?;
        push_unique(
            &mut all,
            choices
                .values()
                .filter(|c| **c != ProjectIsolation::Inherit)
                .map(|c| c.resolve(&global)),
        );
        Ok(all)
    }

    /// The variables and secrets agents of `project` in `isolation` get: the isolation's sign-in,
    /// then the global ones, then the project's, each over the ones before with the same name.
    pub fn secret_env(
        &self,
        project_id: Option<&str>,
        isolation: &Isolation,
    ) -> Result<Vec<(String, String)>> {
        let settings = self.agent_settings()?;
        let mut scopes = vec![isolation.scope_key(), secrets::GLOBAL.to_owned()];
        scopes.extend(project_id.map(secrets::project_scope));
        let mut env: Vec<(String, String)> = Vec::new();
        for scope in &scopes {
            let variables = settings
                .variables(scope)
                .map(|(n, v)| (n.clone(), v.clone()));
            for (name, value) in variables.chain(secrets::env(scope, settings.secret_names(scope)))
            {
                env.retain(|(n, _)| *n != name);
                env.push((name, value));
            }
        }
        Ok(env)
    }
}
