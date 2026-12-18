use super::*;

/// How to read who a Claude Code session is signed in as: `claude auth status` where it runs,
/// so it's the account actually in use, with the name the user gave its sign-in token and the
/// account login folder it signs in with.
#[derive(Clone)]
pub(super) struct AccountCheck {
    pub(super) isolation: Isolation,
    pub(super) req: LaunchRequest,
    pub(super) token_name: Option<String>,
    pub(super) login_dir: Option<PathBuf>,
}

impl AccountCheck {
    /// `None` for agents other than Claude Code.
    pub(super) fn new(
        profile: Option<&AgentProfile>,
        isolation: &Isolation,
        worktree: &Path,
        env: Vec<(String, String)>,
        token_name: Option<String>,
        login_dir: Option<PathBuf>,
    ) -> Option<Self> {
        let profile = profile.filter(|p| p.executable() == Some("claude"))?;
        let claude = profile.command.split_whitespace().next()?;
        Some(Self {
            isolation: isolation.clone(),
            req: LaunchRequest {
                cwd: worktree.to_owned(),
                command: Some(format!("exec {claude} auth status --json")),
                interactive: false,
                stdin: false,
                env,
                session: None,
            },
            token_name,
            login_dir,
        })
    }
}

/// Account checks of running sessions by session id, to run again when their account is signed
/// in again ([`recheck_account`]).
#[derive(Default)]
pub struct AccountChecks(Mutex<HashMap<String, AccountCheck>>);

/// Shows on the session the account of worki's own its agent signs in with, which agents whose
/// login worki links don't report themselves.
pub(super) fn show_linked_account(
    state: &AppState,
    mut info: SessionInfo,
    account: Option<worki_pty::Account>,
) -> SessionInfo {
    if account.is_some() {
        if let Err(e) = state.sessions.set_account(&info.id, account.clone()) {
            tracing::warn!("showing the account of {}: {e:#}", info.id);
        }
        info.account = account;
    }
    info
}

/// Shows on the session who it's signed in as, beside the session so a slow check doesn't hold
/// up its start.
pub(super) fn check_account(state: &AppState, id: &str, check: AccountCheck) {
    let checks = state.app.state::<AccountChecks>();
    checks
        .0
        .lock()
        .unwrap()
        .insert(id.to_owned(), check.clone());
    run_check(&state.app, id, check);
}

/// Checks the running sessions that sign in with the account login folder `dir` again.
pub fn recheck_account(app: &App, dir: &Path) {
    let running: Vec<String> = app
        .state::<AppState>()
        .sessions
        .list()
        .into_iter()
        .filter(|s| s.state == SessionState::Running)
        .map(|s| s.id)
        .collect();
    let state = app.state::<AccountChecks>();
    let due: Vec<(String, AccountCheck)> = {
        let mut checks = state.0.lock().unwrap();
        checks.retain(|id, _| running.contains(id));
        checks
            .iter()
            .filter(|(_, check)| check.login_dir.as_deref() == Some(dir))
            .map(|(id, check)| (id.clone(), check.clone()))
            .collect()
    };
    for (id, check) in due {
        run_check(app, &id, check);
    }
}

pub(super) fn run_check(app: &App, id: &str, check: AccountCheck) {
    let (app, id) = (app.clone(), id.to_owned());
    crate::runtime::spawn(async move {
        match read_account(&check.isolation, &check.req, check.token_name).await {
            Ok(account) => {
                app.state::<AppState>()
                    .sessions
                    .set_account(&id, account)
                    .ok();
            }
            Err(e) => tracing::warn!("checking the account of session {id}: {e}"),
        }
    });
}

pub(super) async fn read_account(
    isolation: &Isolation,
    req: &LaunchRequest,
    token_name: Option<String>,
) -> CmdResult<Option<worki_pty::Account>> {
    let status = run_captured_in(isolation, req.clone()).await?;
    let mut account = crate::agents::account_from_auth_status(&status);
    if let Some(account) = account.as_mut().filter(|a| a.token) {
        account.token_name = token_name;
    }
    Ok(account)
}

pub(super) fn captured(cwd: impl Into<PathBuf>, command: impl Into<String>) -> LaunchRequest {
    LaunchRequest {
        cwd: cwd.into(),
        command: Some(command.into()),
        interactive: false,
        stdin: false,
        env: Vec::new(),
        session: None,
    }
}

/// Runs `req` in `isolation` and returns what it printed.
pub(super) async fn run_captured_in(
    isolation: &Isolation,
    req: LaunchRequest,
) -> CmdResult<String> {
    let isolation = isolation.clone();
    let launch = blocking(move || isolation.backend().launch(&req)).await?;
    worki_core::setup::run_captured(launch).await.map_err(err)
}

/// Refuses to start a session on `account`'s login when it signs in as someone else than the
/// account, asked from inside the worktree's environment, where the login is. When that can't be
/// told (no network, an expired token), the session starts.
pub(super) async fn verify_login(
    state: &AppState,
    isolation: &Isolation,
    worktree: &Path,
    account: &str,
) -> CmdResult<()> {
    let req = captured(worktree, worki_core::agents::LOGIN_PROFILE_SCRIPT);
    let profile = match run_captured_in(isolation, req).await {
        Ok(out) => serde_json::from_str(out.trim()).unwrap_or_default(),
        Err(e) => {
            tracing::warn!("checking who account {account} signs in as: {e}");
            return Ok(());
        }
    };
    state.projects.verify_login(account, &profile).map_err(err)
}
