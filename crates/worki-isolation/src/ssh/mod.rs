//! Agents on another machine, reached over SSH. The project's repository and worktrees live on
//! that host; worki only runs commands there. With `keep_alive`, sessions run inside a tmux
//! server on the host (its own socket, so the user's tmux is untouched) and survive worki
//! quitting or the connection dropping.

use crate::trace::Traced;
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::process::{Command, Output, Stdio};
use std::sync::Mutex;

use anyhow::{bail, Result};

use crate::{
    check_output, ensure_relative, file_contents, home_path, run_with_stdin, valid_env_name,
    Backend, Check, Fix, Isolation, Launch, LaunchRequest, SessionMeta, Workspace,
};

mod backend;
mod passwords;
#[cfg(test)]
mod tests;
mod tmux;

use backend::*;
pub use passwords::*;
pub use tmux::*;

/// tmux socket name (`tmux -L`) on the remote host.
pub const TMUX_SOCKET: &str = "worki";
pub const TMUX_PREFIX: &str = "worki-";
/// Where kept-alive chats keep their input FIFO, output and exit code, under `$HOME`.
const CHAT_DIRS: &str = ".worki/chats";

/// Extra PATH entries for non-login commands: where package managers put git and tmux.
const PATH_PRELUDE: &str =
    "PATH=\"$PATH:/usr/local/bin:/opt/homebrew/bin:/home/linuxbrew/.linuxbrew/bin:$HOME/.local/bin\"; export PATH; ";

const TMUX_CONF: &str = "\
set -gq status off
set -gq mouse on
set -gq history-limit 50000
set -sgq escape-time 0
set -gq default-terminal screen-256color
set -gaq terminal-overrides ,xterm-256color:RGB
set -gq allow-passthrough on
set -gq set-clipboard on
set -gq focus-events on
set -gq aggressive-resize on
set -gq exit-empty on
";

/// Installs tmux with whatever package manager the host has; without root it needs
/// passwordless sudo, otherwise it fails with the command to run by hand.
const INSTALL_TMUX: &str = r#"
command -v tmux >/dev/null 2>&1 && exit 0
if [ "$(id -u)" = 0 ]; then SUDO=; elif sudo -n true 2>/dev/null; then SUDO="sudo -n"; else SUDO=none; fi
if command -v brew >/dev/null 2>&1; then brew install tmux; exit $?; fi
for pm in apt-get dnf yum apk pacman zypper; do
  command -v $pm >/dev/null 2>&1 || continue
  case $pm in
    apt-get) cmd="apt-get update -qq && apt-get install -y -qq tmux" ;;
    dnf|yum) cmd="$pm install -y tmux" ;;
    apk) cmd="apk add --no-cache tmux" ;;
    pacman) cmd="pacman -S --noconfirm tmux" ;;
    zypper) cmd="zypper --non-interactive install tmux" ;;
  esac
  if [ "$SUDO" = none ]; then
    echo "Installing tmux needs root. On the host, run: sudo sh -c '$cmd'" >&2
    exit 1
  fi
  $SUDO sh -c "$cmd"
  exit $?
done
echo "No supported package manager found; install tmux on the host by hand." >&2
exit 1
"#;

/// Where to connect: host (or `~/.ssh/config` alias), optional user and port. Unset values
/// come from the user's SSH config.
#[derive(Debug, Clone, PartialEq, Eq, Hash, Default, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SshTarget {
    pub host: String,
    #[serde(default)]
    pub user: Option<String>,
    #[serde(default)]
    pub port: Option<u16>,
}

impl SshTarget {
    pub fn new(host: impl Into<String>, user: Option<String>, port: Option<u16>) -> Self {
        Self {
            host: host.into(),
            user: user.filter(|u| !u.trim().is_empty()),
            port,
        }
    }

    /// `user@host:port`, leaving out what isn't set.
    pub fn display(&self) -> String {
        let mut s = String::new();
        if let Some(user) = &self.user {
            s.push_str(user);
            s.push('@');
        }
        s.push_str(&self.host);
        if let Some(port) = self.port {
            s.push_str(&format!(":{port}"));
        }
        s
    }

    pub fn validate(&self) -> Result<()> {
        if !valid_host(&self.host) {
            bail!("invalid SSH host: {}", self.host);
        }
        if let Some(user) = &self.user {
            let ok = !user.starts_with('-')
                && user.len() <= 64
                && user
                    .bytes()
                    .all(|b| b.is_ascii_alphanumeric() || b"_.-".contains(&b));
            if !ok {
                bail!("invalid SSH user name: {user}");
            }
        }
        if self.port == Some(0) {
            bail!("invalid SSH port: 0");
        }
        Ok(())
    }

    fn vault_key(&self) -> String {
        format!("ssh-password:{}", self.display())
    }
}

/// How to run `ssh` for a target: arguments up to and including the destination, and the
/// environment the `ssh` process needs (password answering).
pub struct SshCommand {
    pub args: Vec<String>,
    pub env: Vec<(String, String)>,
}

impl SshCommand {
    pub fn std(&self) -> Command {
        let mut cmd = crate::os::command(&crate::os::tool("ssh"), &self.args);
        cmd.envs(self.env.iter().map(|(k, v)| (k, v)));
        cmd
    }
}

pub struct Ssh {
    target: SshTarget,
    keep_alive: bool,
}

/// Quotes `s` as one word for POSIX shells (and fish, which reads `'\''` the same way).
pub fn shell_quote(s: &str) -> String {
    format!("'{}'", s.replace('\'', r"'\''"))
}

/// Valid `ssh` destinations: a `~/.ssh/config` alias or `[user@]host[:port]`-free hostname.
pub fn valid_host(host: &str) -> bool {
    !host.is_empty()
        && host.len() <= 255
        && !host.starts_with('-')
        && host
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b"_.-@".contains(&b))
}

/// `~/.ssh`, created private if missing.
fn ssh_dir() -> PathBuf {
    let dir = home_dir().join(".ssh");
    if !dir.exists() {
        std::fs::create_dir_all(&dir).ok();
        crate::os::set_mode(&dir, crate::os::Mode::Private).ok();
    }
    dir
}

fn control_path() -> String {
    crate::os::shell_path(&ssh_dir().join("worki-%C"))
}

fn home_dir() -> PathBuf {
    dirs::home_dir().unwrap_or_else(std::env::temp_dir)
}

/// `ssh` for `target`. Connections are shared (one login per host for all commands and
/// sessions). `interactive` allocates a terminal. A stored password is answered through
/// `SSH_ASKPASS`; without one, logins must not prompt (keys or ssh-agent).
pub fn ssh_command(target: &SshTarget, interactive: bool) -> SshCommand {
    let mut args: Vec<String> = [
        "-o",
        "ControlMaster=auto",
        "-o",
        &format!("ControlPath={}", control_path()),
        "-o",
        "ControlPersist=600",
        "-o",
        "ServerAliveInterval=15",
        "-o",
        "ServerAliveCountMax=3",
    ]
    .iter()
    .map(|s| s.to_string())
    .collect();
    let mut env = Vec::new();
    let password = password(target);
    match (&password, askpass_program()) {
        (Some(pw), Ok(askpass)) => {
            env.push(("SSH_ASKPASS".to_owned(), crate::os::shell_path(&askpass)));
            env.push(("SSH_ASKPASS_REQUIRE".to_owned(), "force".to_owned()));
            env.push(("WORKI_SSH_PASSWORD".to_owned(), pw.clone()));
            args.extend(["-o", "NumberOfPasswordPrompts=1"].map(String::from));
        }
        _ if !interactive => args.extend(["-o", "BatchMode=yes"].map(String::from)),
        _ => {}
    }
    if interactive {
        args.push("-t".into());
    } else {
        args.extend(["-T", "-o", "ConnectTimeout=10"].map(String::from));
    }
    if let Some(port) = target.port {
        args.extend(["-p".to_owned(), port.to_string()]);
    }
    if let Some(user) = &target.user {
        args.extend(["-l".to_owned(), user.clone()]);
    }
    args.push("--".into());
    args.push(target.host.clone());
    SshCommand { args, env }
}

/// The single command string sent to the remote login shell: `sh -c script _ args…`, so the
/// script runs under `sh` whatever the user's shell is.
pub fn remote_sh(script: &str, args: &[&str]) -> String {
    let mut cmd = format!(
        "sh -c {} _",
        shell_quote(&format!("{PATH_PRELUDE}{script}"))
    );
    for a in args {
        cmd.push(' ');
        cmd.push_str(&shell_quote(a));
    }
    cmd
}

impl Ssh {
    pub fn new(target: SshTarget, keep_alive: bool) -> Self {
        Self { target, keep_alive }
    }

    fn name(&self) -> String {
        self.target.display()
    }

    /// Runs `sh -c script` on the host with `args` as `$1…`, optionally feeding stdin.
    pub fn sh(&self, script: &str, args: &[&str], stdin: Option<&[u8]>) -> Result<Output> {
        let mut cmd = ssh_command(&self.target, false).std();
        cmd.arg(remote_sh(script, args));
        run_with_stdin(&mut cmd, stdin)
    }

    fn checked(
        &self,
        script: &str,
        args: &[&str],
        stdin: Option<&[u8]>,
        what: &str,
    ) -> Result<String> {
        let out = check_output(
            self.sh(script, args, stdin)?,
            &format!("{what} on {}", self.name()),
        )?;
        Ok(String::from_utf8_lossy(&out.stdout).into_owned())
    }

    fn connect_error(&self) -> Option<String> {
        match self.sh("true", &[], None) {
            Ok(out) if out.status.success() => None,
            Ok(out) => Some(crate::stderr_text(&out)),
            Err(e) => Some(e.to_string()),
        }
    }

    fn has(&self, command: &str) -> bool {
        self.sh("command -v \"$1\" >/dev/null 2>&1", &[command], None)
            .is_ok_and(|o| o.status.success())
    }

    /// Writes `env` to a private file on the host and returns its path; the launched script
    /// sources and deletes it, so secrets never appear in a command line.
    fn stage_env(&self, env: &[(String, String)]) -> Result<String> {
        let name = format!("{:016x}", rand_u64());
        self.checked(
            "umask 077 && mkdir -p \"$HOME/.worki/env\" && cat > \"$HOME/.worki/env/$1\" && printf %s \"$HOME/.worki/env/$1\"",
            &[&name],
            Some(env_file(env).as_bytes()),
            "passing the environment",
        )
    }

    /// Program and args that attach to the kept-alive session `id` on the host.
    pub fn attach_launch(&self, session_id: &str) -> Launch {
        let script = format!(
            "exec tmux -L {TMUX_SOCKET} attach-session -t {}",
            shell_quote(&tmux_name(session_id))
        );
        self.interactive_launch(&script, home_dir())
    }

    fn interactive_launch(&self, script: &str, cwd: PathBuf) -> Launch {
        let SshCommand { mut args, mut env } = ssh_command(&self.target, true);
        args.push(remote_sh(script, &[]));
        env.extend([
            ("TERM".to_owned(), "xterm-256color".to_owned()),
            ("COLORTERM".to_owned(), "truecolor".to_owned()),
        ]);
        Launch {
            program: crate::os::tool("ssh"),
            args,
            env,
            clear_env: false,
            cwd,
        }
    }

    /// worki tmux sessions on the host. Empty when tmux or its server isn't there.
    pub fn sessions(&self) -> Result<Vec<RemoteSession>> {
        let listing = self.checked(
            &format!(
                "command -v tmux >/dev/null 2>&1 || exit 0; tmux -L {TMUX_SOCKET} list-sessions -F \
                 '#{{session_name}}\t#{{@worki_worktree}}\t#{{@worki_title}}\t#{{@worki_profile}}\t#{{@worki_kind}}' 2>/dev/null; exit 0"
            ),
            &[],
            None,
            "listing sessions",
        )?;
        Ok(parse_tmux_sessions(&listing))
    }

    pub fn session_exists(&self, session_id: &str) -> bool {
        self.sh(
            &format!("tmux -L {TMUX_SOCKET} has-session -t \"$1\" 2>/dev/null"),
            &[&tmux_name(session_id)],
            None,
        )
        .is_ok_and(|o| o.status.success())
    }

    /// Ends the session and removes what a chat kept on the host.
    pub fn kill_session(&self, session_id: &str) -> Result<()> {
        self.sh(
            &format!(
                "tmux -L {TMUX_SOCKET} kill-session -t \"$1\" 2>/dev/null; \
                 case \"$2\" in ''|*/*|.|..) ;; *) rm -rf \"$HOME/{CHAT_DIRS}/$2\" ;; esac; exit 0"
            ),
            &[&tmux_name(session_id), session_id],
            None,
        )?;
        Ok(())
    }

    /// Whether a kept-alive chat's agent still runs on the host. An error means worki couldn't
    /// tell, such as when the host can't be reached.
    pub fn chat_running(&self, session_id: &str) -> Result<bool> {
        let out = self.checked(
            &format!(
                "[ -p \"$HOME/{CHAT_DIRS}/$1/in\" ] && tmux -L {TMUX_SOCKET} has-session -t \"$2\" 2>/dev/null \
                 && echo running; exit 0"
            ),
            &[session_id, &tmux_name(session_id)],
            None,
            "checking the chat",
        )?;
        Ok(out.trim() == "running")
    }

    /// Program and args that relay the kept-alive chat `id` on the host, its output from the
    /// start (see [`chat_attach_script`]).
    pub fn chat_attach_launch(&self, session_id: &str) -> Launch {
        self.piped_launch(&remote_sh(&chat_attach_script(), &[session_id]))
    }

    fn piped_launch(&self, remote_command: &str) -> Launch {
        let SshCommand { mut args, env } = ssh_command(&self.target, false);
        args.push(remote_command.to_owned());
        Launch {
            program: crate::os::tool("ssh"),
            args,
            env,
            clear_env: false,
            cwd: home_dir(),
        }
    }

    fn start_chat(&self, session: &SessionMeta, cwd: &str, inner: &str) -> Result<Launch> {
        self.install_tmux()?;
        let script =
            format!(
            "d=\"$HOME/{CHAT_DIRS}/$1\"; rm -rf \"$d\" && mkdir -p \"$d\" && chmod 700 \"$d\" && \
             mkfifo \"$d/in\" && : > \"$d/out\" && {}",
            tmux_start(session, cwd, &chat_wrapper(&session.id, inner), Some("chat")),
        );
        self.checked(&script, &[&session.id], None, "starting the chat")?;
        Ok(self.chat_attach_launch(&session.id))
    }

    fn install_tmux(&self) -> Result<()> {
        self.checked(INSTALL_TMUX, &[], None, "installing tmux")
            .map(drop)
    }
}
