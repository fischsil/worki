use super::*;

impl ProjectService {
    pub(super) fn setting<T: DeserializeOwned + Default>(&self, key: &str) -> Result<T> {
        Ok(self.store.get_setting(key)?.unwrap_or_default())
    }

    /// Apps worktrees can be opened in. Filled with the installed well-known apps the first time.
    pub fn opener_settings(&self) -> Result<OpenerSettings> {
        if let Some(settings) = self.store.get_setting(OPENER_SETTINGS_KEY)? {
            return Ok(settings);
        }
        let apps = openers::detect_installed();
        let default_app = apps.first().map(|a| a.id.clone());
        let settings = OpenerSettings {
            apps,
            default_app,
            ..Default::default()
        };
        self.save_opener_settings(&settings)?;
        Ok(settings)
    }

    pub fn save_opener_settings(&self, settings: &OpenerSettings) -> Result<()> {
        self.store.set_setting(OPENER_SETTINGS_KEY, settings)
    }

    pub fn saved_sessions(&self) -> Result<Vec<SavedSession>> {
        self.setting(SAVED_SESSIONS_KEY)
    }

    pub fn save_session(&self, session: SavedSession) -> Result<()> {
        let mut saved = self.saved_sessions()?;
        saved.retain(|s| s.id != session.id);
        saved.push(session);
        self.store.set_setting(SAVED_SESSIONS_KEY, &saved)
    }

    pub fn forget_session(&self, id: &str) -> Result<()> {
        let mut saved = self.saved_sessions()?;
        let before = saved.len();
        saved.retain(|s| s.id != id);
        if saved.len() == before {
            return Ok(());
        }
        self.store.set_setting(SAVED_SESSIONS_KEY, &saved)
    }

    /// Forgets the sessions saved for `worktree`, so a new worktree at the same path starts fresh.
    pub fn forget_sessions_in(&self, worktree: &Path) -> Result<()> {
        self.forget_saved(|s| s.worktree_path == worktree)
    }

    pub fn forget_sessions(&self, ids: &[&str]) -> Result<()> {
        self.forget_saved(|s| ids.contains(&s.id.as_str()))
    }

    pub(super) fn forget_saved(&self, forget: impl Fn(&SavedSession) -> bool) -> Result<()> {
        let mut saved = self.saved_sessions()?;
        let before = saved.len();
        saved.retain(|s| !forget(s));
        if saved.len() == before {
            return Ok(());
        }
        self.store.set_setting(SAVED_SESSIONS_KEY, &saved)
    }

    pub fn ssh_hosts(&self) -> Result<Vec<SshHost>> {
        self.setting(SSH_HOSTS_KEY)
    }

    pub fn ssh_host(&self, id: &str) -> Result<SshHost> {
        self.ssh_hosts()?
            .into_iter()
            .find(|h| h.id == id)
            .ok_or_else(|| Error::SshHostNotFound(id.into()))
    }

    /// Adds or replaces a saved host (a new one when `id` is empty) and updates the projects
    /// connecting through it.
    pub fn save_ssh_host(&self, mut host: SshHost) -> Result<SshHost> {
        host.name = host.name.trim().into();
        host.host = host.host.trim().into();
        host.user = host.user.filter(|u| !u.trim().is_empty());
        if host.name.is_empty() {
            host.name = host.host.clone();
        }
        host.target().validate().map_err(Error::isolation)?;
        if host.id.is_empty() {
            host.id = uuid::Uuid::new_v4().to_string();
        }
        let mut hosts = self.ssh_hosts()?;
        match hosts.iter_mut().find(|h| h.id == host.id) {
            Some(existing) => *existing = host.clone(),
            None => hosts.push(host.clone()),
        }
        self.store.set_setting(SSH_HOSTS_KEY, &hosts)?;
        for mut p in self.store.list_projects()? {
            if let Some(remote) = p
                .remote
                .as_mut()
                .filter(|r| r.host_id.as_deref() == Some(&host.id))
            {
                host.apply(remote);
                self.store.update_project(&p)?;
            }
        }
        Ok(host)
    }

    /// Removes a saved host. Projects using it keep its connection settings as their own.
    pub fn delete_ssh_host(&self, id: &str) -> Result<()> {
        let mut hosts = self.ssh_hosts()?;
        hosts.retain(|h| h.id != id);
        self.store.set_setting(SSH_HOSTS_KEY, &hosts)?;
        for mut p in self.store.list_projects()? {
            if let Some(remote) = p
                .remote
                .as_mut()
                .filter(|r| r.host_id.as_deref() == Some(id))
            {
                remote.host_id = None;
                self.store.update_project(&p)?;
            }
        }
        Ok(())
    }

    pub(super) fn with_saved_host(&self, mut remote: Remote) -> Result<Remote> {
        if let Some(id) = remote.host_id.clone() {
            self.ssh_host(&id)?.apply(&mut remote);
        }
        Ok(remote)
    }

    /// Keep the Mac awake while agent sessions are open.
    pub fn keep_awake(&self) -> Result<bool> {
        self.setting(KEEP_AWAKE_KEY)
    }

    pub fn set_keep_awake(&self, on: bool) -> Result<()> {
        self.store.set_setting(KEEP_AWAKE_KEY, &on)
    }

    /// Let browsers on this computer use the desktop app's backend.
    pub fn browser_access(&self) -> Result<bool> {
        self.setting(BROWSER_ACCESS_KEY)
    }

    pub fn set_browser_access(&self, on: bool) -> Result<()> {
        self.store.set_setting(BROWSER_ACCESS_KEY, &on)
    }

    /// Let browsers on other computers in too, not only on this one.
    pub fn browser_remote(&self) -> Result<bool> {
        self.setting(BROWSER_REMOTE_KEY)
    }

    pub fn set_browser_remote(&self, on: bool) -> Result<()> {
        self.store.set_setting(BROWSER_REMOTE_KEY, &on)
    }

    pub fn push_subscriptions(&self) -> Result<Vec<serde_json::Value>> {
        self.setting(PUSH_SUBSCRIPTIONS_KEY)
    }

    /// Changes the subscriptions one caller at a time, and writes them only when they changed.
    pub fn update_push_subscriptions(
        &self,
        change: impl FnOnce(&mut Vec<serde_json::Value>),
    ) -> Result<()> {
        static EDITING: std::sync::Mutex<()> = std::sync::Mutex::new(());
        let _editing = EDITING.lock().unwrap_or_else(|e| e.into_inner());
        let before = self.push_subscriptions()?;
        let mut list = before.clone();
        change(&mut list);
        if list == before {
            return Ok(());
        }
        self.store.set_setting(PUSH_SUBSCRIPTIONS_KEY, &list)
    }

    /// Script run inside an environment before each snapshot of it is saved.
    pub fn snapshot_cleanup(&self) -> Result<String> {
        self.setting(SNAPSHOT_CLEANUP_KEY)
    }

    pub fn set_snapshot_cleanup(&self, script: &str) -> Result<()> {
        self.store.set_setting(SNAPSHOT_CLEANUP_KEY, &script)
    }

    pub fn isolation_settings(&self) -> Result<IsolationSettings> {
        self.setting(ISOLATION_SETTINGS_KEY)
    }

    pub fn save_isolation_settings(&self, settings: &IsolationSettings) -> Result<()> {
        settings.resources.validate().map_err(Error::isolation)?;
        self.store.set_setting(ISOLATION_SETTINGS_KEY, settings)
    }

    pub fn isolation_for(&self, project: &Project) -> Result<Isolation> {
        if let Some(remote) = &project.remote {
            return Ok(Isolation::Ssh {
                host: remote.host.clone(),
                user: remote.user.clone(),
                port: remote.port,
                keep_alive: remote.keep_alive,
            });
        }
        Ok(project
            .isolation
            .resolve(&self.isolation_settings()?.default))
    }

    pub(super) fn worktree_choices(&self) -> Result<WorktreeChoices> {
        self.setting(WORKTREE_ISOLATION_KEY)
    }

    pub(super) fn save_worktree_choices(&self, choices: &WorktreeChoices) -> Result<()> {
        self.store.set_setting(WORKTREE_ISOLATION_KEY, choices)
    }

    /// Stores the worktree's own choice; `Inherit` forgets it.
    pub(super) fn set_worktree_choice(
        &self,
        worktree: &Path,
        choice: ProjectIsolation,
    ) -> Result<()> {
        let mut choices = self.worktree_choices()?;
        let key = path_key(worktree);
        let changed = if choice == ProjectIsolation::Inherit {
            choices.remove(&key).is_some()
        } else {
            choices.insert(key, choice);
            true
        };
        if changed {
            self.save_worktree_choices(&choices)?;
        }
        Ok(())
    }

    /// The worktree's own choice; `Inherit` means "project default".
    pub fn worktree_isolation_choice(&self, worktree: &Path) -> Result<ProjectIsolation> {
        Ok(self
            .worktree_choices()?
            .remove(&path_key(worktree))
            .unwrap_or_default())
    }
}
