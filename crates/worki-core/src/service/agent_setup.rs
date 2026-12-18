use super::*;

impl ProjectService {
    pub fn agent_settings(&self) -> Result<AgentSettings> {
        let settings: AgentSettings = self.setting(AGENT_SETTINGS_KEY)?;
        Ok(settings
            .with_built_in_agents()
            .with_known_installers()
            .with_accounts_moved())
    }

    /// Moves secrets stored the ways older versions did: one unscoped list, then per isolation.
    /// Call it once at startup.
    pub fn migrate_secrets(&self) -> Result<()> {
        let mut settings = self
            .setting::<AgentSettings>(AGENT_SETTINGS_KEY)?
            .with_accounts_moved();
        let default_scope = self.isolation_settings()?.default.scope_key();
        let mut changed = false;
        if let Some(names) = settings.secrets.remove(LEGACY_SCOPE) {
            for name in &names {
                secrets::adopt_legacy(&default_scope, name)?;
                settings.add_secret(&default_scope, name);
            }
            changed = true;
        }
        changed |= Self::move_secrets_to_global(&mut settings, &default_scope)?;
        if changed {
            self.save_agent_settings(&settings)?;
        }
        Ok(())
    }

    /// Secrets used to be kept per isolation. Those you manage move to the global ones; sign-in
    /// tokens stay with their isolation.
    pub(super) fn move_secrets_to_global(
        settings: &mut AgentSettings,
        default_scope: &str,
    ) -> Result<bool> {
        let moves = settings.secrets_to_globalize(default_scope);
        for (scope, name) in &moves {
            secrets::adopt(scope, secrets::GLOBAL, name)?;
            settings.remove_secret(scope, name);
            settings.add_secret(secrets::GLOBAL, name);
        }
        settings.secrets.retain(|_, names| !names.is_empty());
        Ok(!moves.is_empty())
    }

    /// The environment `worktree`'s agents run in (call after `grant_access`).
    pub async fn agent_instance(
        &self,
        project: &Project,
        worktree: &Path,
        isolation: &Isolation,
    ) -> Result<Arc<dyn Backend>> {
        let backend = isolation.backend();
        let ws = Self::workspace(project, Some(worktree));
        blocking(move || Ok(Arc::from(backend.instance_for(&ws).unwrap_or(backend)))).await
    }

    /// Makes sure `executable` runs in `instance`: when it's missing there, calls `installing` and
    /// installs it with its known installer. Returns whether it installed it.
    pub async fn ensure_agent(
        &self,
        instance: Arc<dyn Backend>,
        isolation: &Isolation,
        executable: &str,
        log: impl Fn(LogLine) + Send + Sync + Clone + 'static,
    ) -> Result<bool> {
        let (check, exe) = (instance.clone(), executable.to_owned());
        if blocking(move || Ok(check.which(&exe).is_some())).await? {
            return Ok(false);
        }
        let label = isolation.label();
        if !instance.capabilities().install {
            return Err(Error::Isolation(format!(
                "`{executable}` isn't installed for {label}. Open Isolation and use “Use my installation” under Agents."
            )));
        }
        log(LogLine::Info(format!(
            "`{executable}` isn't installed for {label} yet. Installing it…"
        )));
        let output = Arc::new(std::sync::Mutex::new(Vec::new()));
        let lines = output.clone();
        self.install_in(isolation, instance.as_ref(), executable, move |line| {
            log(line.clone());
            let (LogLine::Info(text)
            | LogLine::Stdout(text)
            | LogLine::Stderr(text)
            | LogLine::Command(text)) = line;
            let mut lines = lines.lock().unwrap();
            lines.push(text);
            let excess = lines.len().saturating_sub(10);
            lines.drain(..excess);
        })
        .await
        .map_err(|e| {
            let tail = output.lock().unwrap().join("\n");
            Error::Isolation(format!(
                "Couldn't install `{executable}` for {label}: {e}\n{tail}"
            ))
        })?;
        Ok(true)
    }

    /// Answers `executable`'s trust question for `worktree` in `instance` (see
    /// `agents::trust_worktree`).
    pub async fn trust_worktree(
        &self,
        instance: Arc<dyn Backend>,
        executable: &str,
        repo: &Path,
        worktree: &Path,
    ) -> Result<()> {
        let (exe, repo, worktree) = (executable.to_owned(), repo.to_owned(), worktree.to_owned());
        blocking(move || crate::agents::trust_worktree(instance.as_ref(), &exe, &repo, &worktree))
            .await
    }

    /// Links the folder of `executable` in `instance` to the one it mounts, for an agent that
    /// can't be told its folder.
    pub async fn link_agent_dir(&self, instance: &dyn Backend, executable: &str) -> Result<()> {
        let Some(script) = worki_isolation::link_agent_dir_script(executable) else {
            return Ok(());
        };
        let req = LaunchRequest {
            cwd: "/tmp".into(),
            command: Some(script),
            interactive: false,
            stdin: false,
            env: Vec::new(),
            session: None,
        };
        let launch = instance.launch(&req).map_err(Error::isolation)?;
        crate::setup::run_captured(launch).await.map(drop)
    }

    pub(super) async fn install_in(
        &self,
        isolation: &Isolation,
        instance: &dyn Backend,
        command: &str,
        log: impl Fn(LogLine) + Send + Sync + Clone + 'static,
    ) -> Result<()> {
        let script = self
            .agent_settings()?
            .installer_of(command)
            .ok_or_else(|| Error::NoInstaller(command.into()))?;
        log(LogLine::Info(format!("$ {script}")));
        let req = LaunchRequest {
            cwd: "/tmp".into(),
            command: Some(script),
            interactive: false,
            stdin: false,
            env: self.secret_env(None, isolation)?,
            session: None,
        };
        let launch = instance.launch(&req).map_err(Error::isolation)?;
        run_logged(launch, log).await
    }

    pub fn save_agent_settings(&self, settings: &AgentSettings) -> Result<()> {
        self.store.set_setting(AGENT_SETTINGS_KEY, settings)
    }

    pub fn update_agent_settings(&self, change: impl FnOnce(&mut AgentSettings)) -> Result<()> {
        let mut settings = self.agent_settings()?;
        change(&mut settings);
        self.save_agent_settings(&settings)
    }
}
