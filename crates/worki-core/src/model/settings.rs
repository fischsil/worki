use super::*;

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct AgentProfile {
    pub id: String,
    pub name: String,
    /// Shell command line, run through the user's login shell.
    pub command: String,
    /// Shell code that installs the agent inside an isolated environment.
    #[serde(default)]
    pub install: Option<String>,
}

impl AgentProfile {
    pub fn executable(&self) -> Option<&str> {
        self.command.split_whitespace().next()
    }
}

/// Codex install commands earlier worki versions saved into profiles: through npm (0.2.8 and
/// earlier), and into `CODEX_HOME`, which is the worktree's mounted Codex folder.
pub(super) const OLD_CODEX_INSTALLERS: [&str; 2] = [
    r#"npm install -g --prefix "$HOME/.local" @openai/codex"#,
    "curl -fsSL https://chatgpt.com/codex/install.sh | CODEX_NON_INTERACTIVE=1 sh",
];

pub(super) fn known_installer(executable: &str) -> Option<&'static str> {
    worki_isolation::BuiltInAgent::of(executable).map(|a| a.installer)
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct AgentSettings {
    pub profiles: Vec<AgentProfile>,
    pub default_profile: Option<String>,
    /// Per isolation scope (`Isolation::scope_key`), names of environment variables whose
    /// values live in the Keychain and are passed to agents running there. Earlier versions
    /// stored one global list; it is read into [`LEGACY_SCOPE`] and moved on load.
    #[serde(default, deserialize_with = "scoped_secrets")]
    pub secrets: BTreeMap<String, Vec<String>>,
    /// Per managed scope (`global`, `project:<id>`), environment variables whose values aren't
    /// secret, so they are kept here instead of the Keychain.
    #[serde(default)]
    pub variables: BTreeMap<String, BTreeMap<String, String>>,
    /// Starts Claude Code sessions with Remote Control, to continue them from claude.ai/code
    /// or the Claude app.
    #[serde(default)]
    pub remote_control: bool,
    /// Starts Codex chats with Remote Control, to continue them from the ChatGPT app.
    #[serde(default)]
    pub codex_remote_control: bool,
    /// Starts Antigravity terminals with Remote Control (`agy --remote-control`); its chats
    /// have none.
    #[serde(default)]
    pub agy_remote_control: bool,
    /// Claude Code settings passed to sessions in isolated environments, on top of the
    /// environment's own (`--settings`).
    #[serde(default = "default_claude_settings")]
    pub claude_settings: JsonObject,
    /// Names the user gave sign-in tokens, by the token's fingerprint (`secrets::fingerprint`),
    /// shown when a session signs in with one, since Claude Code can't tell whose account it is.
    #[serde(default)]
    pub token_names: BTreeMap<String, String>,
    /// Logins of worki's own for agents in [`worki_isolation::BUILT_IN_AGENTS`], each in its folder
    /// (`paths::account_dir`).
    #[serde(default)]
    pub accounts: Vec<Account>,
    /// The account each agent's projects use unless they pick another, by agent.
    #[serde(default)]
    pub default_accounts: BTreeMap<String, String>,
    /// By agent, then project id: the account the project picked, or `None` for none.
    #[serde(default)]
    pub account_choices: BTreeMap<String, BTreeMap<String, Option<String>>>,
    /// How a project's Claude Code sessions sign in to its account, by project id, where it isn't
    /// [`AccountSignIn::Folder`].
    #[serde(default)]
    pub project_sign_in: BTreeMap<String, AccountSignIn>,
    /// Claude Code's account choices as worki 0.6 saved them, moved to the fields above on load.
    #[serde(default, rename = "projectAccounts", skip_serializing)]
    pub(super) legacy_project_accounts: BTreeMap<String, String>,
    #[serde(default, rename = "defaultAccount", skip_serializing)]
    pub(super) legacy_default_account: Option<String>,
}

pub type JsonObject = serde_json::Map<String, serde_json::Value>;

pub fn default_claude_settings() -> JsonObject {
    JsonObject::from_iter([(
        "sandbox".to_owned(),
        serde_json::json!({
            "enabled": false,
            "allowUnsandboxedCommands": true,
            "network": { "allowAllUnixSockets": true },
            "filesystem": { "allowWrite": ["/"] },
        }),
    )])
}

pub const LEGACY_SCOPE: &str = "legacy";

pub(super) fn scoped_secrets<'de, D: serde::Deserializer<'de>>(
    d: D,
) -> Result<BTreeMap<String, Vec<String>>, D::Error> {
    #[derive(Deserialize)]
    #[serde(untagged)]
    enum Stored {
        Scoped(BTreeMap<String, Vec<String>>),
        Global(Vec<String>),
    }
    Ok(match Stored::deserialize(d)? {
        Stored::Scoped(map) => map,
        Stored::Global(names) if names.is_empty() => BTreeMap::new(),
        Stored::Global(names) => BTreeMap::from([(LEGACY_SCOPE.to_owned(), names)]),
    })
}

impl Default for AgentSettings {
    fn default() -> Self {
        Self {
            profiles: worki_isolation::BUILT_IN_AGENTS
                .iter()
                .map(|a| AgentProfile {
                    id: a.executable.into(),
                    name: a.title.into(),
                    command: a.executable.into(),
                    install: Some(a.installer.into()),
                })
                .collect(),
            default_profile: Some("claude".into()),
            secrets: BTreeMap::new(),
            variables: BTreeMap::new(),
            remote_control: false,
            codex_remote_control: false,
            agy_remote_control: false,
            claude_settings: default_claude_settings(),
            token_names: BTreeMap::new(),
            accounts: Vec::new(),
            default_accounts: BTreeMap::new(),
            account_choices: BTreeMap::new(),
            project_sign_in: BTreeMap::new(),
            legacy_project_accounts: BTreeMap::new(),
            legacy_default_account: None,
        }
    }
}

/// Built-in agents worki no longer has. Agents you add get random ids, so these ids are only ever
/// the built-ins'.
pub(super) const RETIRED_BUILT_INS: &[&str] = &["gemini"];

impl AgentSettings {
    /// The install command of the agent profile that runs `executable`, if it has one.
    pub fn installer_of(&self, executable: &str) -> Option<String> {
        self.profiles
            .iter()
            .find(|p| p.executable() == Some(executable))
            .and_then(|p| p.install.clone())
            .filter(|s| !s.trim().is_empty())
    }

    pub fn secret_names(&self, scope: &str) -> &[String] {
        self.secrets
            .get(scope)
            .map(Vec::as_slice)
            .unwrap_or_default()
    }

    /// The account of `agent` a project uses: its own choice, else the agent's default.
    pub fn account_of(&self, agent: &str, project_id: &str) -> Option<&String> {
        match self.choice_of(agent, project_id) {
            Some(chosen) => chosen.as_ref(),
            None => self.default_accounts.get(agent),
        }
    }

    /// The account of `agent` the project picked itself, leaving out the default.
    pub fn chosen_account_of(&self, agent: &str, project_id: &str) -> Option<&String> {
        self.choice_of(agent, project_id).and_then(Option::as_ref)
    }

    fn choice_of(&self, agent: &str, project_id: &str) -> Option<&Option<String>> {
        self.account_choices
            .get(agent)
            .and_then(|projects| projects.get(project_id))
    }

    /// The Claude Code account a project's sessions use.
    pub fn claude_account_of(&self, project_id: &str) -> Option<&String> {
        self.account_of(CLAUDE, project_id)
    }

    /// How a project's Claude Code sessions sign in: its own choice, signing in themselves
    /// without an account.
    pub fn sign_in_of(&self, project_id: &str) -> AccountSignIn {
        match self.claude_account_of(project_id) {
            None => AccountSignIn::Session,
            Some(_) => self
                .project_sign_in
                .get(project_id)
                .copied()
                .unwrap_or_default(),
        }
    }

    /// Moves Claude Code's account choices from where worki 0.6 kept them.
    pub fn with_accounts_moved(mut self) -> Self {
        if let Some(id) = self.legacy_default_account.take() {
            self.default_accounts.entry(CLAUDE.to_owned()).or_insert(id);
        }
        let legacy = std::mem::take(&mut self.legacy_project_accounts);
        let choices = self.account_choices.entry(CLAUDE.to_owned()).or_default();
        for (project, id) in legacy {
            choices.entry(project).or_insert(Some(id));
        }
        self.account_choices
            .retain(|_, choices| !choices.is_empty());
        self
    }

    /// How a project's Claude sessions on the Mac sign in: with the account's token when the
    /// project picked it, else with the Mac's own login. The Mac keeps Claude Code's login in
    /// the Keychain, which an account's login folder can't stand in for.
    pub fn mac_sign_in_of(&self, project_id: &str) -> AccountSignIn {
        match (
            self.claude_account_of(project_id),
            self.project_sign_in.get(project_id),
        ) {
            (Some(_), Some(AccountSignIn::Token)) => AccountSignIn::Token,
            _ => AccountSignIn::Session,
        }
    }

    /// A name is either a secret or a plain variable in a scope, never both.
    pub fn add_secret(&mut self, scope: &str, name: &str) {
        self.remove_variable(scope, name);
        let names = self.secrets.entry(scope.to_owned()).or_default();
        if !names.iter().any(|n| n == name) {
            names.push(name.to_owned());
        }
    }

    pub fn remove_secret(&mut self, scope: &str, name: &str) {
        if let Some(names) = self.secrets.get_mut(scope) {
            names.retain(|n| n != name);
        }
    }

    pub fn variables(&self, scope: &str) -> impl Iterator<Item = (&String, &String)> {
        self.variables.get(scope).into_iter().flatten()
    }

    pub fn set_variable(&mut self, scope: &str, name: &str, value: &str) {
        self.remove_secret(scope, name);
        self.variables
            .entry(scope.to_owned())
            .or_default()
            .insert(name.to_owned(), value.to_owned());
    }

    pub fn remove_variable(&mut self, scope: &str, name: &str) {
        if let Some(vars) = self.variables.get_mut(scope) {
            vars.remove(name);
            if vars.is_empty() {
                self.variables.remove(scope);
            }
        }
    }

    /// `(scope, name)` of the secrets kept per isolation that aren't sign-in tokens, the
    /// default isolation's first, so its value wins where several have one.
    pub fn secrets_to_globalize(&self, default_scope: &str) -> Vec<(String, String)> {
        let mut scopes: Vec<&String> = self
            .secrets
            .keys()
            .filter(|s| !crate::secrets::is_managed_scope(s))
            .collect();
        scopes.sort_by_key(|s| *s != default_scope);
        scopes
            .into_iter()
            .flat_map(|scope| {
                self.secret_names(scope)
                    .iter()
                    .filter(|n| !crate::agents::is_sign_in_secret(n))
                    .map(move |n| (scope.clone(), n.clone()))
            })
            .collect()
    }

    /// Fills in install commands for known agents saved before installs existed, and replaces
    /// worki's earlier Codex installs.
    pub fn with_known_installers(mut self) -> Self {
        for p in &mut self.profiles {
            if p.install.is_none()
                || OLD_CODEX_INSTALLERS.contains(&p.install.as_deref().unwrap_or_default())
            {
                p.install = p.executable().and_then(known_installer).map(Into::into);
            }
        }
        self
    }

    /// Claude Code and Codex, which are always offered: added back in front when missing.
    /// Adds the built-in agents a saved list lacks, each after the built-in before it.
    pub fn with_built_in_agents(mut self) -> Self {
        self.profiles
            .retain(|p| !RETIRED_BUILT_INS.contains(&p.id.as_str()));
        let mut at = 0;
        for built_in in Self::default().profiles {
            match self.profiles.iter().position(|p| p.id == built_in.id) {
                Some(i) => at = i + 1,
                None => {
                    self.profiles.insert(at, built_in);
                    at += 1;
                }
            }
        }
        self
    }

    /// The "Remote Control for every session" setting of the agent run by `executable`, for
    /// agents that have one.
    pub fn remote_control_mut(&mut self, executable: &str) -> Option<&mut bool> {
        match executable {
            "claude" => Some(&mut self.remote_control),
            "codex" => Some(&mut self.codex_remote_control),
            "agy" => Some(&mut self.agy_remote_control),
            _ => None,
        }
    }

    pub fn profile(&self, id: &str) -> Option<&AgentProfile> {
        self.profiles.iter().find(|p| p.id == id)
    }

    pub fn default_profile(&self) -> Option<&AgentProfile> {
        self.default_profile
            .as_deref()
            .and_then(|id| self.profile(id))
            .or(self.profiles.first())
    }
}

#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct IsolationSettings {
    /// Used by projects whose isolation is `inherit`.
    pub default: Isolation,
    /// Stop worktree containers and sandboxes when worki quits instead of leaving them running.
    #[serde(default)]
    pub stop_on_quit: bool,
    /// CPUs and memory for new containers and sandboxes; projects can override them.
    #[serde(default)]
    pub resources: worki_isolation::Resources,
}
