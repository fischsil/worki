use super::*;

pub(crate) struct Prepared {
    pub(super) project: Project,
    pub(super) profile: Option<AgentProfile>,
    pub isolation: Isolation,
    pub(super) id: String,
    pub(super) title: String,
    pub env: Vec<(String, String)>,
    pub confined: bool,
    pub(super) remote_control: bool,
    /// Claude Code settings for the session: the user's in isolated environments, else none.
    pub(super) claude_settings: JsonObject,
    /// The name the user gave the sign-in token the session gets, if any.
    pub(super) token_name: Option<String>,
    /// The account login folder the session signs in with, if it has one.
    pub(super) login_dir: Option<PathBuf>,
    /// The account of worki's own the agent signs in with, for agents whose login worki links.
    pub(super) linked_account: Option<worki_pty::Account>,
}

/// Names of the events the session start sends; `ui/src/lib/events.ts` has the same.
pub mod events {
    pub const AGENT_INSTALLED: &str = "agent-installed";
    pub const AGENT_SIGN_IN: &str = "agent-sign-in";
    pub const AGENT_SIGNED_IN: &str = "agent-signed-in";
}

/// Lets the worktree offer a snapshot after its agent was installed into its environment.
#[derive(Clone, serde::Serialize)]
#[serde(rename_all = "camelCase")]
pub(super) struct AgentInstalled {
    pub(super) project_id: String,
    pub(super) worktree_path: PathBuf,
    pub(super) agent: String,
}

/// Gets the profile's agent ready where the worktree's agents run: installed (offering a
/// snapshot when that was into a container or sandbox), its trust question answered in an
/// isolated environment, and Codex signed in there.
pub(super) async fn ready_agent(
    state: &AppState,
    project: &Project,
    worktree: &Path,
    isolation: &Isolation,
    profile: &AgentProfile,
    log: &Log,
) -> CmdResult<()> {
    let Some(executable) = profile.executable() else {
        return Ok(());
    };
    if *isolation == Isolation::None {
        return Ok(());
    }
    let projects = &state.projects;
    let instance = projects
        .agent_instance(project, worktree, isolation)
        .await
        .map_err(err)?;
    let agent = profile.name.clone();
    log.step(format!("Checking {agent} is installed…"));
    let installed = projects
        .ensure_agent(instance.clone(), isolation, executable, {
            let log = log.clone();
            move |line| log.line(line)
        })
        .await
        .map_err(err)?;
    if installed && isolation.is_container() {
        let event = AgentInstalled {
            project_id: project.id.clone(),
            worktree_path: worktree.to_owned(),
            agent: agent.clone(),
        };
        state.app.emit(events::AGENT_INSTALLED, event);
    }
    if isolation.is_container() {
        projects
            .link_agent_dir(instance.as_ref(), executable)
            .await
            .map_err(err)?;
    } else if isolation.is_confined() {
        log.step(format!("Trusting the worktree for {agent}…"));
        projects
            .trust_worktree(instance.clone(), executable, &project.repo_path, worktree)
            .await
            .map_err(err)?;
    }
    if isolation.is_confined() && ChatAgent::of(profile) == Some(ChatAgent::Codex) {
        crate::agents::sign_in_codex(state, instance, worktree, &agent).await?;
    }
    Ok(())
}

/// Gets the worktree's environment and agent ready for a session, as an activity.
pub(crate) async fn prepare(
    state: &AppState,
    project_id: &str,
    worktree_path: &Path,
    profile_id: Option<&str>,
    id: Option<String>,
) -> CmdResult<Prepared> {
    let settings = state.projects.agent_settings().map_err(err)?;
    let profile = profile_id
        .map(|id| {
            settings
                .profile(id)
                .cloned()
                .ok_or_else(|| format!("unknown agent profile {id}"))
        })
        .transpose()?;
    let name = profile.as_ref().map_or("shell", |p| p.name.as_str());
    let title = format!("Start {name}");
    let scope = Scope::worktree(worktree_path).in_project(project_id);
    track(state.app.clone(), title, scope, |log| {
        prepare_steps(state, project_id, worktree_path, settings, profile, id, log)
    })
    .await
}

#[allow(clippy::too_many_lines)]
pub(super) async fn prepare_steps(
    state: &AppState,
    project_id: &str,
    worktree_path: &Path,
    settings: AgentSettings,
    profile: Option<AgentProfile>,
    id: Option<String>,
    log: Log,
) -> CmdResult<Prepared> {
    let projects = &state.projects;
    let project = projects.project(project_id).map_err(err)?;

    let isolation = projects
        .isolation_for_worktree(&project, worktree_path)
        .map_err(err)?;
    isolation.validate().map_err(err)?;

    if isolation != Isolation::None {
        log.step(format!("Checking {} is ready…", isolation.label()));
        let check = isolation.clone();
        blocking(move || check.backend().ready()).await?;
    }

    let in_use =
        state.sessions.list().iter().any(|s| {
            s.worktree_path == worktree_path && s.state == SessionState::Running && !s.panel
        });
    let outdated = if in_use {
        Outdated::Refuse
    } else {
        Outdated::Replace
    };
    if isolation.is_container() {
        log.step("Getting the worktree's container ready…");
    }
    let (_, home) = projects
        .grant_access_with(&project, Some(worktree_path), outdated)
        .await
        .map_err(err)?;
    let account = home
        .as_ref()
        .filter(|h| h.login_dir.is_some())
        .and_then(|h| h.account.as_deref());
    let verify = async {
        match account {
            Some(account) => {
                log.step("Checking who the account signs in as…");
                verify_login(state, &isolation, worktree_path, account).await
            }
            None => Ok(()),
        }
    };
    let ready = async {
        match &profile {
            Some(p) => ready_agent(state, &project, worktree_path, &isolation, p, &log).await,
            None => Ok(()),
        }
    };
    tokio::try_join!(verify, ready)?;
    let executable = profile.as_ref().and_then(AgentProfile::executable);
    let is_claude = executable == Some("claude");
    let mac_sign_in =
        is_claude && home.is_none() && worki_core::ProjectService::on_mac(&project, &isolation);
    let mac_token = if mac_sign_in {
        projects.mac_claude_token(&project).map_err(err)?
    } else {
        None
    };
    let with_token = mac_token.is_some()
        || home
            .as_ref()
            .is_some_and(|h| h.sign_in == AccountSignIn::Token);

    let id = id.unwrap_or_else(|| uuid::Uuid::new_v4().to_string());
    let title = profile
        .as_ref()
        .map(|p| p.name.clone())
        .unwrap_or_else(|| "Shell".into());
    let mut env = session_env(&id, worktree_path);
    env.extend(
        projects
            .secret_env(Some(&project.id), &isolation)
            .map_err(err)?,
    );
    let linked_account = match profile.as_ref().and_then(AgentProfile::executable) {
        Some(executable) => projects
            .linked_account(&project, &isolation, executable)
            .map_err(err)?
            .map(|a| worki_pty::Account {
                email: a.email,
                plan: a.plan,
                organization: a.organization,
                ..Default::default()
            }),
        None => None,
    };
    if let Some(secret) = worki_core::agents::claude_sign_in_secret() {
        // The token the project's sign-in gives the session, replacing any other; `None` where
        // the session signs in itself.
        let token = match &home {
            Some(home) => match home.sign_in {
                AccountSignIn::Session => None,
                AccountSignIn::Folder => {
                    // The login is the account's, shared with its other projects: switching it
                    // from one session would switch them all. Sign in again under Settings ›
                    // Accounts instead.
                    env.extend(
                        ["DISABLE_LOGIN_COMMAND", "DISABLE_LOGOUT_COMMAND"]
                            .map(|var| (var.to_owned(), "1".to_owned())),
                    );
                    Some(None)
                }
                AccountSignIn::Token => Some(Some(
                    home.account
                        .as_deref()
                        .and_then(|a| secrets::account_token(a, secret))
                        .ok_or("This project signs in with its account's token, but none is stored. Add it in the project's settings.")?,
                )),
            },
            // On the Mac a token in the environment would override the Keychain login.
            None if mac_sign_in => Some(mac_token),
            None => None,
        };
        if let Some(token) = token {
            env.retain(|(name, _)| name != secret);
            env.extend(token.map(|token| (secret.to_owned(), token)));
        }
    }
    let login_dir = home.and_then(|h| h.login_dir);
    let confined = isolation.is_confined();
    let token_name = env
        .iter()
        .find_map(|(_, value)| settings.token_names.get(&secrets::fingerprint(value)))
        .cloned();
    let remote_control = match executable {
        Some("claude") => settings.remote_control && !with_token,
        Some("codex") => settings.codex_remote_control,
        // agy exits at once when asked for Remote Control while signing in with an API key.
        Some("agy") => settings.agy_remote_control && !worki_core::agents::has_gemini_api_key(&env),
        _ => false,
    };
    if remote_control && is_claude {
        log.step("Allowing Remote Control…");
        allow_remote_control(&isolation).await;
    }
    Ok(Prepared {
        project,
        profile,
        isolation,
        id,
        title,
        env,
        confined,
        remote_control,
        claude_settings: if confined {
            settings.claude_settings
        } else {
            JsonObject::new()
        },
        token_name,
        login_dir,
        linked_account,
    })
}
