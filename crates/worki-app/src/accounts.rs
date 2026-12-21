use std::collections::HashMap;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::mpsc;
use std::sync::Mutex;
use std::time::Duration;

use crate::ws::Stream;
use crate::State;
use serde::Serialize;
use worki_core::{agents, paths, Account, CLAUDE};
use worki_isolation::{account_launch, agent_login_launch, AccountRun, BuiltInAgent};
use worki_pty::{Captured, Exit, PtyInput};

use crate::activity::{track, Scope};
use crate::{blocking, err, AppState, CmdResult};

/// Sign-ins in progress, by id (an account's, or `codex:<worktree>` for Codex's in a worktree):
/// where the code the user pastes goes, and how they're cancelled. Each has a number, so a
/// sign-in that ends doesn't drop a newer one of the same id.
#[derive(Default)]
pub struct Logins {
    running: Mutex<HashMap<String, (u64, mpsc::Sender<PtyInput>)>>,
    started: AtomicU64,
}

pub struct Running<'a> {
    logins: &'a Logins,
    key: String,
    number: u64,
}

impl Drop for Running<'_> {
    fn drop(&mut self) {
        self.logins
            .running
            .lock()
            .unwrap()
            .retain(|key, (n, _)| *key != self.key || *n != self.number);
    }
}

impl Logins {
    /// Registers a sign-in as `key` until the returned guard drops, stopping an older one of the
    /// same key. Also returns where its input arrives.
    pub fn start(&self, key: String) -> (Running<'_>, mpsc::Receiver<PtyInput>) {
        let (input, received) = mpsc::channel();
        let number = self.started.fetch_add(1, Ordering::SeqCst);
        if let Some((_, older)) = self
            .running
            .lock()
            .unwrap()
            .insert(key.clone(), (number, input))
        {
            older.send(PtyInput::Kill).ok();
        }
        let running = Running {
            logins: self,
            key,
            number,
        };
        (running, received)
    }

    fn input(&self, id: &str) -> Option<mpsc::Sender<PtyInput>> {
        self.running
            .lock()
            .unwrap()
            .get(id)
            .map(|(_, input)| input.clone())
    }
}

#[derive(Clone, Serialize)]
#[serde(rename_all = "camelCase", tag = "kind")]
pub enum LoginEvent {
    /// The page to approve the sign-in on, which then shows the code to paste.
    Url {
        url: String,
    },
    Output {
        line: String,
    },
    /// The code to enter on the sign-in page, for a sign-in that takes nothing back.
    Code {
        code: String,
    },
}

#[worki_macros::command(changes(AgentSettings))]
pub fn add_account(state: State<'_, AppState>, agent: String) -> CmdResult<Account> {
    state.projects.add_account(&agent).map_err(err)
}

#[worki_macros::command(changes(AgentSettings))]
pub fn set_default_account(state: State<'_, AppState>, id: String) -> CmdResult<()> {
    state.projects.set_default_account(&id).map_err(err)
}

/// Returns warnings about environments that couldn't be cleaned up.
#[worki_macros::command(changes(AgentSettings, AccountToken))]
pub async fn remove_account(state: State<'_, AppState>, id: String) -> CmdResult<Option<String>> {
    let scope = Scope::default();
    let warnings = track(
        state.app.clone(),
        "Remove account",
        scope,
        |log| async move {
            log.step("Removing the environments of the projects that use it…");
            state.projects.remove_account(&id).await.map_err(err)
        },
    )
    .await?;
    Ok((!warnings.is_empty()).then(|| warnings.join("\n")))
}

/// Signs the account in with its agent's own sign-in in a throwaway container, as sign-in `id`:
/// it sends the sign-in page's link, then the code to enter there or waits for the code that
/// page shows ([`enter_login_code`]).
#[worki_macros::command(changes(AgentSettings))]
pub async fn log_in_account(
    state: State<'_, AppState>,
    logins: State<'_, Logins>,
    id: String,
    on_event: Stream<LoginEvent>,
) -> CmdResult<Account> {
    let account = state.projects.account(&id).map_err(err)?;
    if account.agent == CLAUDE {
        log_in_claude_account(state, logins, account, on_event).await
    } else {
        log_in_linked_account(state, logins, account, on_event).await
    }
}

/// Signs a Claude Code account in with `claude auth login`.
async fn log_in_claude_account(
    state: &AppState,
    logins: &Logins,
    account: Account,
    on_event: Stream<LoginEvent>,
) -> CmdResult<Account> {
    let id = account.id.clone();
    let scratch = throwaway_config("sign-in")?;
    let staged = throwaway_config("login")?;
    let command = BuiltInAgent::of(CLAUDE)
        .and_then(|a| a.sign_in)
        .ok_or("Claude Code has no sign-in.")?;
    let (config, login) = (scratch.path().to_owned(), staged.path().to_owned());
    let start = move || account_launch(&config, Some(&login), command, true);
    run_sign_in(logins, id, command, start, on_event, |_| false).await?;
    state
        .projects
        .accept_sign_in(&account.id, scratch.path(), staged.path())
        .map_err(err)?;
    let account = state.projects.account(&account.id).map_err(err)?;
    refresh(state, account).await
}

/// A Claude Code config folder for one sign-in or check, deleted afterwards, so an account's
/// folder never gets more than its login and who it is. Under worki's data folder, which the
/// container engines share.
fn throwaway_config(what: &str) -> CmdResult<tempfile::TempDir> {
    let dir = paths::data_dir().join("tmp");
    std::fs::create_dir_all(&dir).map_err(err)?;
    tempfile::Builder::new()
        .prefix(&format!("{what}-"))
        .tempdir_in(dir)
        .map_err(err)
}

/// Gets a sign-in token for the account with `claude setup-token`, signed in like
/// [`log_in_claude_account`] (as the sign-in `token:<id>`), and stores it. The token never
/// leaves the backend.
#[worki_macros::command(changes(AccountToken))]
pub async fn obtain_account_token(
    logins: State<'_, Logins>,
    id: String,
    on_event: Stream<LoginEvent>,
) -> CmdResult<()> {
    let scratch = throwaway_config("setup-token")?;
    let (command, config) = ("claude setup-token", scratch.path().to_owned());
    let output = run_sign_in(
        logins,
        format!("token:{id}"),
        command,
        move || account_launch(&config, None, command, true),
        on_event,
        |line| line.contains("sk-ant-"),
    )
    .await;
    let token =
        agents::find_claude_token(&output?).ok_or("`claude setup-token` didn't print a token.")?;
    worki_core::secrets::set_account_token(&id, token_name()?, Some(&token)).map_err(err)
}

/// Runs the sign-in `command` that `start` launches, as sign-in `key`: sends the sign-in page's
/// link, passes on output lines `hide` doesn't match, and takes the code the page shows
/// ([`enter_login_code`]). Returns all the output.
async fn run_sign_in(
    logins: &Logins,
    key: String,
    command: &'static str,
    start: impl FnOnce() -> anyhow::Result<AccountRun> + Send + 'static,
    on_event: Stream<LoginEvent>,
    hide: fn(&str) -> bool,
) -> CmdResult<String> {
    let (_running, received) = logins.start(key);
    blocking(move || {
        let run = start()?;
        let launch = &run.launch;
        let mut output = String::new();
        let mut pending = String::new();
        let mut sent_url = false;
        let mut device_code = None;
        let spec = Captured {
            program: &launch.program,
            args: &launch.args,
            env: &launch.env,
            cwd: &launch.cwd,
            cols: 2000,
            timeout: Duration::from_secs(15 * 60),
        };
        let code = worki_pty::run_interactive(spec, Some(received), |bytes| {
            let text = agents::strip_ansi(&String::from_utf8_lossy(bytes));
            output.push_str(&text);
            pending.push_str(&text);
            if !sent_url {
                if let Some((url, code)) = device_sign_in(&output) {
                    sent_url = true;
                    on_event.send(LoginEvent::Url { url });
                    on_event.send(LoginEvent::Code { code: code.clone() });
                    device_code = Some(code);
                } else if let Some(url) = sign_in_url(&output) {
                    sent_url = true;
                    on_event.send(LoginEvent::Url { url });
                }
            }
            for line in agents::take_lines(&mut pending) {
                let is_code = device_code.as_deref() == Some(line.trim());
                if !line.contains("https://") && !is_code && !hide(&line) {
                    on_event.send(LoginEvent::Output { line });
                }
            }
        });
        match code? {
            Exit::Code(0) => Ok(output),
            Exit::Code(code) => anyhow::bail!("`{command}` exited ({code}) without signing in."),
            Exit::Killed | Exit::TimedOut => anyhow::bail!("The sign-in was stopped."),
        }
    })
    .await
}

/// Types the code the sign-in page showed into the waiting `claude auth login`.
#[worki_macros::command]
pub fn enter_login_code(logins: State<'_, Logins>, id: String, code: String) -> CmdResult<()> {
    logins
        .input(&id)
        .ok_or("This sign-in has ended.")?
        .send(PtyInput::Text(format!("{}\r", code.trim())))
        .map_err(err)
}

#[worki_macros::command]
pub fn cancel_login(logins: State<'_, Logins>, id: String) {
    if let Some(input) = logins.input(&id) {
        input.send(PtyInput::Kill).ok();
    }
}

async fn refresh(state: &AppState, mut account: Account) -> CmdResult<Account> {
    let account_dir = paths::account_dir(&account.id);
    let login_dir = agents::account_login_dir(&account_dir).map_err(err)?;
    let scratch = throwaway_config("auth-status")?;
    agents::copy_login_identity(&login_dir, scratch.path()).map_err(err)?;
    let (config, run_login) = (scratch.path().to_owned(), login_dir.clone());
    let command = "claude auth status --json || true";
    let run = blocking(move || account_launch(&config, Some(&run_login), command, false)).await?;
    let status = worki_core::setup::run_captured(run.launch.clone())
        .await
        .map_err(err)?;
    let login = crate::agents::account_from_auth_status(&status).filter(|a| !a.token);
    (account.email, account.plan, account.organization) = login
        .map(|l| (l.email, l.plan, l.organization))
        .unwrap_or_default();
    state.projects.save_account(&account).map_err(err)?;
    crate::sessions::recheck_account(&state.app, &login_dir);
    Ok(account)
}

/// Signs an account in whose login worki links into environments, in a staging home, so a
/// sign-in that fails leaves the account's login as it was.
async fn log_in_linked_account(
    state: &AppState,
    logins: &Logins,
    account: Account,
    on_event: Stream<LoginEvent>,
) -> CmdResult<Account> {
    let (login, sign_in) = BuiltInAgent::of(&account.agent)
        .and_then(|a| Some((a, a.sign_in?)))
        .ok_or("worki has no accounts for this agent.")?;
    let install = state
        .projects
        .agent_settings()
        .map_err(err)?
        .installer_of(login.executable)
        .ok_or_else(|| {
            format!(
                "No install command for {} to sign in with.",
                login.executable
            )
        })?;
    let staged = throwaway_config("agent-sign-in")?;
    let home = staged.path().to_owned();
    let start = move || agent_login_launch(login, &home, &install, sign_in);
    let id = account.id;
    run_sign_in(logins, id.clone(), sign_in, start, on_event, |_| false).await?;
    state
        .projects
        .accept_agent_sign_in(&id, staged.path())
        .map_err(err)
}

/// Picks the account of `agent` the project uses: the default one, `account_id`, or none.
#[worki_macros::command(changes(AgentSettings))]
pub fn set_project_account(
    state: State<'_, AppState>,
    project_id: String,
    agent: String,
    use_default: bool,
    account_id: Option<String>,
) -> CmdResult<()> {
    let choice = (!use_default).then_some(account_id);
    state
        .projects
        .set_project_account(&project_id, &agent, choice)
        .map_err(err)
}

#[worki_macros::command(changes(AgentSettings))]
pub fn set_project_sign_in(
    state: State<'_, AppState>,
    project_id: String,
    sign_in: worki_core::AccountSignIn,
) -> CmdResult<()> {
    state
        .projects
        .set_project_sign_in(&project_id, sign_in)
        .map_err(err)
}

#[worki_macros::command]
pub fn project_environment(
    state: State<'_, AppState>,
    project_id: String,
) -> CmdResult<worki_core::ProjectEnvironment> {
    state.projects.project_environment(&project_id).map_err(err)
}

#[worki_macros::command(changes(ProjectEnvironment))]
pub fn set_project_environment(
    state: State<'_, AppState>,
    project_id: String,
    environment: worki_core::ProjectEnvironment,
) -> CmdResult<()> {
    state
        .projects
        .set_project_environment(&project_id, environment)
        .map_err(err)
}

#[worki_macros::command]
pub fn project_shared_dir(project_id: String) -> std::path::PathBuf {
    worki_core::paths::project_shared_dir(&project_id)
}

/// The project's own folder for `agent`: its settings, history and memory.
#[worki_macros::command]
pub fn project_agent_dir(project_id: String, agent: String) -> std::path::PathBuf {
    worki_core::paths::project_agent_dir(&project_id, &agent)
}

fn token_name() -> CmdResult<&'static str> {
    agents::claude_sign_in_secret().ok_or_else(|| "Claude Code has no sign-in token".into())
}

/// Whether the account has a sign-in token stored; never reads it.
#[worki_macros::command]
pub fn account_token_set(account_id: String) -> CmdResult<bool> {
    Ok(worki_core::secrets::has_account_token(
        &account_id,
        token_name()?,
    ))
}

/// Stores the account's sign-in token (`claude setup-token`), or removes it with `None`.
#[worki_macros::command(changes(AccountToken))]
pub fn set_account_token(account_id: String, token: Option<String>) -> CmdResult<()> {
    let token = token.map(|t| t.trim().to_owned()).filter(|t| !t.is_empty());
    worki_core::secrets::set_account_token(&account_id, token_name()?, token.as_deref())
        .map_err(err)
}

/// What Grok prints before the page and code of its device sign-in.
pub(crate) const GROK_SIGN_IN_PROMPT: &str = "To sign in, open this URL";

/// The page and code of a device sign-in, which takes nothing back: Codex's and Grok's.
fn device_sign_in(output: &str) -> Option<(String, String)> {
    if let Some(at) = output.find(GROK_SIGN_IN_PROMPT) {
        return crate::agents::device_code(&output[at..]);
    }
    let start = output.find("https://")?;
    let rest = &output[start..];
    match rest.split_whitespace().next()?.contains("/device") {
        true => crate::agents::device_code(rest),
        false => device_sign_in(&rest["https://".len()..]),
    }
}

/// The authorize link in `claude auth login`'s or Antigravity's sign-in output.
fn sign_in_url(output: &str) -> Option<String> {
    let complete = &output[..output.rfind(char::is_whitespace)?];
    complete
        .split_whitespace()
        .find(|w| w.starts_with("https://") && w.contains("oauth"))
        .map(str::to_owned)
}

#[cfg(test)]
mod tests {
    #[test]
    fn finds_the_sign_in_link() {
        let output = "Browser didn't open? Use the url below to sign in (c to copy)\n\n\
https://claude.ai/oauth/authorize?code=true&client_id=abc&state=xyz\n\nPaste code here if prompted >";
        assert_eq!(
            super::sign_in_url(output).as_deref(),
            Some("https://claude.ai/oauth/authorize?code=true&client_id=abc&state=xyz")
        );
        assert_eq!(super::sign_in_url("Opening https://claude.ai\n"), None);
        assert_eq!(super::sign_in_url("\nhttps://claude.ai/oauth/auth"), None);
    }

    #[test]
    fn finds_grok_device_sign_in_page_and_code() {
        let output = "Grok installed, see https://x.ai/build/changelog\n\
To sign in, open this URL in your browser:\n\n  https://accounts.x.ai/activate?code=ABCD-1234\n\n\
Confirm this code in your browser:\n\n  ABCD-1234\n\n";
        assert_eq!(
            super::device_sign_in(output),
            Some((
                "https://accounts.x.ai/activate?code=ABCD-1234".into(),
                "ABCD-1234".into()
            ))
        );
    }

    #[test]
    fn finds_the_device_sign_in_page_and_code() {
        let output = "Installing… see https://github.com/openai/codex/releases\n\
1. Open this link in your browser and sign in to your account\n   https://auth.openai.com/codex/device\n\n\
2. Enter this one-time code (expires in 15 minutes)\n   AB12-CD34Z\n";
        assert_eq!(
            super::device_sign_in(output),
            Some((
                "https://auth.openai.com/codex/device".into(),
                "AB12-CD34Z".into()
            ))
        );
        assert_eq!(
            super::device_sign_in("https://accounts.google.com/o/oauth2/v2/auth"),
            None
        );
    }

    #[test]
    fn finds_the_google_sign_in_link() {
        let output = "Please visit the following URL to authorize the application:\n\n\
https://accounts.google.com/o/oauth2/v2/auth?redirect_uri=https%3A%2F%2Fcodeassist.google.com&state=abc\n\n\
Enter the authorization code: ";
        assert_eq!(
            super::sign_in_url(output).as_deref(),
            Some("https://accounts.google.com/o/oauth2/v2/auth?redirect_uri=https%3A%2F%2Fcodeassist.google.com&state=abc")
        );
    }
}
