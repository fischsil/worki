use super::*;

impl ProjectService {
    /// A new account of `agent`, to sign in next; the first one becomes its default.
    pub fn add_account(&self, agent: &str) -> Result<Account> {
        Self::agent_login(agent)?;
        let account = Account::new(agent);
        self.update_agent_settings(|s| {
            s.accounts.push(account.clone());
            s.default_accounts
                .entry(account.agent.clone())
                .or_insert_with(|| account.id.clone());
        })?;
        Ok(account)
    }

    pub fn account(&self, id: &str) -> Result<Account> {
        self.agent_settings()?
            .accounts
            .into_iter()
            .find(|a| a.id == id)
            .ok_or_else(|| Error::AccountNotFound(id.into()))
    }

    /// Saves who the account signs in as.
    pub fn save_account(&self, account: &Account) -> Result<()> {
        self.update_account(&account.id, |saved| *saved = account.clone())
    }

    pub(super) fn update_account(&self, id: &str, change: impl FnOnce(&mut Account)) -> Result<()> {
        self.update_agent_settings(|s| {
            if let Some(saved) = s.accounts.iter_mut().find(|a| a.id == id) {
                change(saved);
            }
        })
    }

    pub(super) fn agent_login(agent: &str) -> Result<&'static worki_isolation::BuiltInAgent> {
        worki_isolation::BuiltInAgent::of(agent)
            .ok_or_else(|| Error::Account(format!("worki has no accounts for {agent}.")))
    }

    /// The account's login folder, which the environments on it mount.
    pub fn login_dir(id: &str) -> Result<PathBuf> {
        agents::account_login_dir(&paths::account_dir(id)).map_err(Error::isolation)
    }

    /// Takes the login file a sign-in left in `staged`, its home, as the account's: for agents
    /// whose login worki links ([`worki_isolation::BuiltInAgent::links_login`]).
    pub fn accept_agent_sign_in(&self, id: &str, staged: &Path) -> Result<Account> {
        let account = self.account(id)?;
        let login = Self::agent_login(&account.agent)?;
        let file = staged.join(login.link());
        if !file.is_file() {
            return Err(Error::Account(
                "The sign-in ended without leaving a login.".into(),
            ));
        }
        std::fs::rename(&file, Self::login_dir(id)?.join(login.file))?;
        self.refresh_linked_account(id)
    }

    /// Notes who the account signs in as, from its login file, for agents whose login worki
    /// links.
    pub(super) fn refresh_linked_account(&self, id: &str) -> Result<Account> {
        let account = self.account(id)?;
        let login = Self::agent_login(&account.agent)?;
        let email = agents::login_email(login, &Self::login_dir(id)?.join(login.file));
        self.update_account(id, |a| a.email = email)?;
        self.account(id)
    }

    /// Removes the account and its login. Projects that used it fall back to their agent's
    /// default account (another one, when it was the default), and their environments are
    /// removed so none keeps the deleted login mounted.
    pub async fn remove_account(&self, id: &str) -> Result<Vec<String>> {
        let account = self.account(id)?;
        let agent = account.agent.as_str();
        let settings = self.agent_settings()?;
        let users: Vec<Project> = self
            .list_projects()?
            .into_iter()
            .filter(|p| settings.account_of(agent, &p.id).map(String::as_str) == Some(id))
            .collect();
        self.update_agent_settings(|s| {
            s.accounts.retain(|a| a.id != id);
            if let Some(choices) = s.account_choices.get_mut(agent) {
                choices.retain(|_, chosen| chosen.as_deref() != Some(id));
            }
            if s.default_accounts.get(agent).map(String::as_str) == Some(id) {
                match s.accounts.iter().find(|a| a.agent == agent) {
                    Some(next) => {
                        let next = next.id.clone();
                        s.default_accounts.insert(agent.to_owned(), next);
                    }
                    None => {
                        s.default_accounts.remove(agent);
                    }
                }
            }
        })?;
        let dir = paths::account_dir(id);
        if dir.exists() {
            std::fs::remove_dir_all(&dir)?;
        }
        if let (CLAUDE, Some(secret)) = (agent, agents::claude_sign_in_secret()) {
            secrets::set_account_token(id, secret, None)?;
        }
        let mut warnings = Vec::new();
        for project in &users {
            let mut isolations = self.project_isolations(project)?;
            isolations.retain(Isolation::is_container);
            warnings.extend(self.forget_environments(project, isolations).await?);
        }
        Ok(warnings)
    }

    pub fn set_default_account(&self, id: &str) -> Result<()> {
        let account = self.account(id)?;
        self.update_agent_settings(|s| {
            s.default_accounts.insert(account.agent, account.id);
        })
    }

    /// Picks the account of `agent` the project uses: `None` for the default one, `Some(None)`
    /// for none. Login folders are mounted when an environment is created, so each worktree's
    /// environment is replaced at a session start when nothing runs in it (see
    /// [`Self::grant_access_with`]).
    pub fn set_project_account(
        &self,
        project_id: &str,
        agent: &str,
        choice: Option<Option<String>>,
    ) -> Result<()> {
        Self::agent_login(agent)?;
        self.update_agent_settings(|s| {
            let choices = s.account_choices.entry(agent.to_owned()).or_default();
            match choice {
                Some(chosen) => {
                    choices.insert(project_id.to_owned(), chosen);
                }
                None => {
                    choices.remove(project_id);
                }
            }
            s.account_choices.retain(|_, choices| !choices.is_empty());
        })
    }

    /// Adds the folders of agents whose login worki links for `project`'s sessions with
    /// `isolation` to `ws`, and the login folders of the accounts they use there
    /// ([`Self::linked_account_id`]). Each folder is the project's own, or the worktree's as
    /// `scope` says, or in containers without an account always the worktree's; its login file
    /// links to the account's. On the Mac each starts from the agent's in your home folder, and
    /// one that can't be told its folder also gets a home folder of its own
    /// ([`worki_isolation::mac_agent_home`]). Blocking.
    pub(super) fn add_linked_agent_homes(
        project: &Project,
        isolation: &Isolation,
        settings: &AgentSettings,
        scope: FilesScope,
        ws: &mut Workspace,
    ) -> Result<()> {
        let home = match Self::on_mac(project, isolation) {
            true => Some(agents::home().map_err(Error::isolation)?),
            false => None,
        };
        for agent in worki_isolation::BUILT_IN_AGENTS
            .iter()
            .filter(|a| a.links_login)
        {
            let exe = agent.executable;
            let account = Self::linked_account_id(settings, project, isolation, exe);
            if account.is_none() && !isolation.is_container() {
                continue;
            }
            let login_dir = account.map(|a| Self::login_dir(a)).transpose()?;
            let scope = account.map_or(FilesScope::Worktree, |_| scope);
            let dir = Self::agent_dir(project, ws.worktree.as_deref(), exe, scope);
            if let Some(home) = &home {
                agents::start_mac_agent_dir(agent, &dir, home).map_err(Error::isolation)?;
            }
            agents::link_login(&dir, agent.file, login_dir.as_deref()).map_err(Error::isolation)?;
            if let (Some(home), worki_isolation::DirEnv::Linked(_)) = (&home, &agent.dir_env) {
                let fake = worki_isolation::mac_agent_home(&dir, exe);
                agents::mirror_home(&fake, home, agent.dir, &dir).map_err(Error::isolation)?;
            }
            ws.agent_dirs.insert(exe.to_owned(), dir);
            ws.logins.extend(login_dir.map(|l| (exe.to_owned(), l)));
        }
        Ok(())
    }

    /// `exe`'s own folder for `project`'s sessions in `worktree`: the project's, or the
    /// worktree's as `scope` says.
    pub(super) fn agent_dir(
        project: &Project,
        worktree: Option<&Path>,
        exe: &str,
        scope: FilesScope,
    ) -> PathBuf {
        match (scope, worktree) {
            (FilesScope::Worktree, Some(worktree)) => {
                paths::worktree_dir(&project.id, worktree).join(exe)
            }
            _ => paths::project_agent_dir(&project.id, exe),
        }
    }

    /// The account whose login `executable`, an agent whose login worki links, signs `project`'s
    /// sessions with `isolation` in: in containers the project's or the default one, on the Mac
    /// as you only one the project picked, as sessions there otherwise use your own login.
    pub fn linked_account(
        &self,
        project: &Project,
        isolation: &Isolation,
        executable: &str,
    ) -> Result<Option<Account>> {
        if !worki_isolation::BuiltInAgent::of(executable).is_some_and(|a| a.links_login) {
            return Ok(None);
        }
        let settings = self.agent_settings()?;
        let id = Self::linked_account_id(&settings, project, isolation, executable);
        Ok(id.and_then(|id| settings.accounts.iter().find(|a| &a.id == id).cloned()))
    }

    /// The id of [`Self::linked_account`].
    pub(super) fn linked_account_id<'a>(
        settings: &'a AgentSettings,
        project: &Project,
        isolation: &Isolation,
        executable: &str,
    ) -> Option<&'a String> {
        if isolation.is_container() {
            settings.account_of(executable, &project.id)
        } else if Self::on_mac(project, isolation) {
            settings.chosen_account_of(executable, &project.id)
        } else {
            None
        }
    }

    /// Whether `project`'s sessions with `isolation` run on this Mac as you.
    pub(super) fn on_mac(project: &Project, isolation: &Isolation) -> bool {
        *isolation == Isolation::None && project.remote.is_none()
    }

    /// The token `project`'s Claude sessions on the Mac sign in with, when they use their
    /// account's; fails when that account has none stored.
    pub fn mac_claude_token(
        &self,
        project: &Project,
        isolation: &Isolation,
    ) -> Result<Option<String>> {
        if *isolation != Isolation::None || project.remote.is_some() {
            return Ok(None);
        }
        let settings = self.agent_settings()?;
        let (AccountSignIn::Token, Some(account), Some(secret)) = (
            settings.mac_sign_in_of(&project.id),
            settings.claude_account_of(&project.id),
            agents::claude_sign_in_secret(),
        ) else {
            return Ok(None);
        };
        secrets::account_token(account, secret)
            .map(Some)
            .ok_or_else(|| {
                Error::Account(
                "This project signs in with its account's token, but none is stored. Add it in \
                 the project's settings."
                    .into(),
            )
            })
    }

    pub fn set_project_sign_in(&self, project_id: &str, sign_in: AccountSignIn) -> Result<()> {
        self.update_agent_settings(|s| match sign_in {
            AccountSignIn::Folder => {
                s.project_sign_in.remove(project_id);
            }
            other => {
                s.project_sign_in.insert(project_id.to_owned(), other);
            }
        })
    }

    pub fn project_environment(&self, project_id: &str) -> Result<ProjectEnvironment> {
        Ok(self
            .project_environments()?
            .remove(project_id)
            .unwrap_or_default())
    }

    /// By project id, for the projects whose environment isn't the default.
    pub fn project_environments(&self) -> Result<BTreeMap<String, ProjectEnvironment>> {
        self.setting(PROJECT_ENVIRONMENTS_KEY)
    }

    /// The environment takes effect in each worktree at its next session start while nothing
    /// runs in it (see [`Self::grant_access_with`]); who may run tasks there, at once.
    pub fn set_project_environment(&self, project_id: &str, env: ProjectEnvironment) -> Result<()> {
        env.resources.validate().map_err(Error::isolation)?;
        let mut all: BTreeMap<String, ProjectEnvironment> =
            self.setting(PROJECT_ENVIRONMENTS_KEY)?;
        if env == ProjectEnvironment::default() {
            all.remove(project_id);
        } else {
            all.insert(project_id.to_owned(), env);
        }
        self.store.set_setting(PROJECT_ENVIRONMENTS_KEY, &all)
    }

    /// Where Claude Code keeps its files for `project`'s sessions in `worktree` with `isolation`,
    /// and how they sign in; `None` outside containers, where they use the environment's own. The
    /// config folder is the project's own, or the worktree's, never one other projects use; with
    /// the account's login only the login is shared. Without an account, sessions sign in
    /// themselves, and each worktree keeps its folder and that login to itself. Each folder
    /// starts from the account's (or a worktree's from the project's) on first use.
    pub(super) fn claude_home(
        &self,
        project: &Project,
        worktree: Option<&Path>,
        isolation: &Isolation,
        settings: &AgentSettings,
        environment: &ProjectEnvironment,
    ) -> Result<Option<ClaudeHome>> {
        if !isolation.is_container() {
            return Ok(None);
        }
        let sign_in = settings.sign_in_of(&project.id);
        let account = settings
            .claude_account_of(&project.id)
            .filter(|_| sign_in != AccountSignIn::Session)
            .cloned();
        let account_dir = account.as_deref().map(paths::account_dir);
        let mut dir = paths::project_claude_dir(&project.id);
        let project_paths = [project.repo_path.as_path(), project.worktree_root.as_path()];
        agents::start_claude_dir(&dir, account_dir.as_deref(), &project_paths)
            .map_err(Error::isolation)?;
        let scope = match sign_in {
            AccountSignIn::Session => FilesScope::Worktree,
            _ => environment.claude_files,
        };
        if let (FilesScope::Worktree, Some(worktree)) = (scope, worktree) {
            let own = paths::worktree_dir(&project.id, worktree).join("claude");
            agents::start_claude_dir(&own, Some(&dir), &[worktree, &project.repo_path])
                .map_err(Error::isolation)?;
            dir = own;
        }
        let login_dir = match (sign_in, &account) {
            (AccountSignIn::Folder, Some(account)) => Some(self.ready_login(account, &dir)?),
            _ => None,
        };
        Ok(Some(ClaudeHome {
            account,
            sign_in,
            dir,
            login_dir,
        }))
    }

    /// The Claude Code config folders sessions signing in with `account`'s login use: those of
    /// the projects on it, and of their worktrees that have their own.
    pub(super) fn login_configs(&self, account: &str) -> Result<Vec<PathBuf>> {
        let settings = self.agent_settings()?;
        let mut configs = Vec::new();
        for project in self.list_projects()? {
            let on_login = settings.claude_account_of(&project.id).map(String::as_str)
                == Some(account)
                && settings.sign_in_of(&project.id) == AccountSignIn::Folder;
            if !on_login {
                continue;
            }
            configs.push(paths::project_claude_dir(&project.id));
            let worktrees = paths::project_dir(&project.id).join("worktrees");
            for entry in std::fs::read_dir(worktrees).into_iter().flatten().flatten() {
                configs.push(entry.path().join("claude"));
            }
        }
        Ok(configs)
    }

    /// Takes the login a sign-in through worki left in `staged`, with `config` as Claude Code's
    /// folder, as `account`'s: unless it signed in as someone else than the account was, or as
    /// another account already added. The account's own login stays as it was then.
    pub fn accept_sign_in(&self, account: &str, config: &Path, staged: &Path) -> Result<()> {
        let login = Self::login_dir(account)?;
        if let Some(new) = agents::config_owner(config) {
            if let Some(old) =
                agents::login_owner(&login).filter(|old| old.organization != new.organization)
            {
                return Err(Error::Account(format!(
                    "You signed in as {}, but this account is {}. Sign in with the browser signed \
                     in to claude.ai as {1}, or add {0} as another account.",
                    new.name(),
                    old.name()
                )));
            }
            let settings = self.agent_settings()?;
            let taken = settings
                .accounts
                .iter()
                .filter(|a| a.id != account && a.agent == CLAUDE)
                .any(|other| {
                    agents::account_login_dir(&paths::account_dir(&other.id))
                        .ok()
                        .and_then(|login| agents::login_owner(&login))
                        .is_some_and(|o| o.organization == new.organization)
                });
            if taken {
                return Err(Error::Account(format!(
                    "{} is already added as another account.",
                    new.name()
                )));
            }
        }
        let file = worki_isolation::LOGIN_FILE;
        std::fs::rename(staged.join(file), login.join(file))?;
        self.update_account(account, |a| a.signed_in_as = None)?;
        self.keep_signed_in_identity(account, config)
    }

    /// Notes who `profile` (the output of [`agents::LOGIN_PROFILE_SCRIPT`] for `account`'s login)
    /// says the login signs in as, and its plan when that's the account; fails when it's someone
    /// else.
    pub fn verify_login(&self, account: &str, profile: &serde_json::Value) -> Result<()> {
        let login = Self::login_dir(account)?;
        let other = agents::foreign_login(&login, profile);
        let plan = profile["organization"]["organization_type"]
            .as_str()
            .filter(|_| other.is_none())
            .map(|t| t.strip_prefix("claude_").unwrap_or(t).to_owned());
        let saved = self.account(account)?;
        let plan = plan.or(saved.plan.clone());
        if saved.signed_in_as != other || saved.plan != plan {
            self.update_account(account, |a| {
                a.signed_in_as = other.clone();
                a.plan = plan;
            })?;
        }
        match other {
            None => Ok(()),
            Some(other) => {
                let me = agents::login_owner(&login);
                let me = me.as_ref().map_or("this account", |o| o.name());
                Err(Error::Account(format!(
                    "The login of {me} signs in as {other} now. Sign {me} in again under \
                     Settings › Accounts, with the browser signed in to claude.ai as {me}."
                )))
            }
        }
    }

    /// After signing `account` in through worki with `config` as Claude Code's folder: keeps who
    /// it signed in as next to the login, and gives that to the config folders sessions on the
    /// login use, so they don't hold on to who it was before.
    pub(super) fn keep_signed_in_identity(&self, account: &str, config: &Path) -> Result<()> {
        let login = Self::login_dir(account)?;
        agents::keep_login_identity(&login, config).map_err(Error::isolation)?;
        let configs = self.login_configs(account)?;
        agents::give_login_identity(&login, &configs).map_err(Error::isolation)
    }

    /// The account's login folder for a session using the config folder `dir`, with who the login
    /// is given to `dir`, which can still name the account its project used before.
    pub(super) fn ready_login(&self, account: &str, dir: &Path) -> Result<PathBuf> {
        let login = Self::login_dir(account)?;
        agents::copy_login_identity(&login, dir).map_err(Error::isolation)?;
        Ok(login)
    }

    /// Moves what projects need out of the account folders, which older versions used as every
    /// project's config folder, and empties them down to the login. Once per account; call it
    /// before any session starts.
    pub fn tidy_account_folders(&self) -> Result<()> {
        let settings = self.agent_settings()?;
        let projects = self.list_projects()?;
        for account in settings.accounts.iter().filter(|a| a.agent == CLAUDE) {
            let users: Vec<(PathBuf, Vec<&Path>)> = projects
                .iter()
                .filter(|p| settings.claude_account_of(&p.id) == Some(&account.id))
                .map(|p| {
                    let paths = vec![p.repo_path.as_path(), p.worktree_root.as_path()];
                    (paths::project_claude_dir(&p.id), paths)
                })
                .collect();
            agents::tidy_account_dir(&paths::account_dir(&account.id), &users)
                .map_err(Error::isolation)?;
        }
        Ok(())
    }
}
