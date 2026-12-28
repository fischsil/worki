use crate::trace::Traced;
use std::path::{Path, PathBuf};
use std::process::{Command, Output, Stdio};

use anyhow::{bail, Context, Result};

use crate::acl::{Access, Acl, ACL};
use crate::none::shell_args;
use crate::{
    check_output, command_path, current_user, ensure_relative, ensure_valid_env, file_contents,
    home_path, main_checkout_refused, pack_home_files, run_with_stdin, vault, Backend,
    Capabilities, Check, Fix, Isolation, Launch, LaunchRequest, Workspace, AGENT_GROUP,
    READ_FILE_SCRIPT, WRITE_FILE_SCRIPT,
};

#[cfg_attr(target_os = "macos", path = "macos.rs")]
#[cfg_attr(target_os = "linux", path = "linux.rs")]
mod platform;
use platform::{run_admin, AGENT_SHELL, PROFILE_FILE};

mod backend;
#[cfg(test)]
mod tests;

/// User Isolation runs agents in linked worktrees only: in the main checkout, `.git` itself holds
/// the index and HEAD, so all of it would have to be writable, config and hooks included, and
/// ACLs can't put read-only folders on top the way container mounts do. Returns the worktree's
/// resolved path.
fn linked_worktree(repo: &Path, worktree: &Path) -> anyhow::Result<PathBuf> {
    let worktree = canonical(worktree)?;
    if worktree == canonical(repo)? {
        bail!("{}", main_checkout_refused(&worktree));
    }
    Ok(worktree)
}

/// What to share of an install: the folder holding the binary, so files it needs and
/// updates in place stay readable, but only the binary itself in your general `bin` folders,
/// where the files next to it are unrelated.
fn install_of(binary: &Path, home: Option<&Path>) -> Result<PathBuf> {
    let dir = binary.parent().context("executable has no parent folder")?;
    let general = home.is_some_and(|home| {
        [".local/bin", "bin"]
            .iter()
            .any(|bin| crate::same_dir(&home.join(bin), dir))
    });
    Ok(if general { binary } else { dir }.to_path_buf())
}

fn canonical(path: &Path) -> anyhow::Result<PathBuf> {
    path.canonicalize()
        .with_context(|| format!("resolve {}", path.display()))
}

const SYSTEM_PATH: &str = "/usr/bin:/bin:/usr/sbin:/sbin";
const SYSTEM_GIT: &str = "/usr/bin/git";

/// Sourced from the agent's [`PROFILE_FILE`]; rewritten by every `prepare`, so it can evolve.
const AGENT_PROFILE: &str = r#"# Managed by worki; rewritten on setup.
if [ -x /opt/homebrew/bin/brew ]; then eval "$(/opt/homebrew/bin/brew shellenv)"; fi
if [ -x /usr/local/bin/brew ]; then eval "$(/usr/local/bin/brew shellenv)"; fi
export PATH="$HOME/.local/bin:$PATH"
"#;

const SOURCE_PROFILE: &str = r#"[ -f "$HOME/.worki/profile.sh" ] && . "$HOME/.worki/profile.sh""#;

/// Runs agents as a dedicated, hidden macOS user. The human user may switch to it through a
/// sudoers rule installed once by [`MacUser::provision`]; file access comes from ACLs.
pub struct MacUser {
    user: String,
    human: String,
}

impl MacUser {
    pub fn new(user: String) -> Self {
        Self {
            user,
            human: current_user(),
        }
    }

    fn sudo(&self) -> Command {
        let mut cmd = Command::new("/usr/bin/sudo");
        // worki's own working folder is inside the human's home, which the agent can't enter;
        // tools like git refuse to start in a folder they can't read.
        cmd.current_dir("/")
            .env_clear()
            .env("PATH", SYSTEM_PATH)
            .args(["-n", "-u", &self.user, "-H", "--"]);
        cmd
    }

    fn sudo_output(&self, args: &[&str]) -> Option<Output> {
        self.sudo()
            .args(args)
            .stdin(Stdio::null())
            .traced()
            .output()
            .ok()
    }

    fn sudo_ok(&self, args: &[&str]) -> bool {
        self.sudo_output(args).is_some_and(|o| o.status.success())
    }

    fn can_sudo(&self) -> bool {
        self.sudo_ok(&["/usr/bin/true"])
    }

    fn user_exists(&self) -> bool {
        Command::new("/usr/bin/id")
            .args(["-u", &self.user])
            .traced()
            .output()
            .is_ok_and(|o| o.status.success())
    }

    fn agent_git(&self, args: &[&str]) -> Option<String> {
        let mut full = vec![SYSTEM_GIT, "config", "--global"];
        full.extend_from_slice(args);
        self.sudo_output(&full)
            .filter(|o| o.status.success())
            .map(|o| String::from_utf8_lossy(&o.stdout).trim().to_owned())
    }

    /// A machine without git has no git config to set up; only plain-folder projects work there.
    fn is_prepared(&self) -> bool {
        !Path::new(SYSTEM_GIT).exists()
            || self
                .agent_git(&["--get-all", "safe.directory"])
                .is_some_and(|v| v.lines().any(|l| l == "*"))
    }

    /// Earlier versions kept a keychain password for the agent user here; removal still clears it.
    fn vault_key(&self) -> String {
        format!("keychain:{}", self.user)
    }

    /// Runs `args` as the agent user inside the platform's sandbox, which hides what sessions
    /// can't see whatever the file modes allow.
    fn sandboxed(&self, args: &[&str]) -> Option<Output> {
        let mut full = platform::sandbox(&self.user, Path::new("/"));
        full.extend(args.iter().map(|a| a.to_string()));
        self.sudo_output(&full.iter().map(String::as_str).collect::<Vec<_>>())
            .filter(|o| o.status.success())
    }

    fn can_read(&self, path: &Path) -> bool {
        self.sandboxed(&["/bin/test", "-r", &path.to_string_lossy()])
            .is_some()
    }

    /// An empty listing reveals nothing: the sandbox puts an empty folder over your home.
    fn can_list(&self, path: &Path) -> bool {
        self.sandboxed(&["/bin/ls", "-A", &path.to_string_lossy()])
            .is_some_and(|o| !o.stdout.is_empty())
    }

    fn can_write(&self, path: &Path) -> bool {
        self.sudo_ok(&["/bin/test", "-w", &path.to_string_lossy()])
    }

    /// Runs a small `sh` script as the agent user in its home, with `args` as `$1…`.
    fn sh(&self, script: &str, args: &[&str], stdin: Option<&[u8]>) -> Result<Output> {
        let mut cmd = self.sudo();
        cmd.args([
            crate::os::sh().as_str(),
            "-c",
            &format!("cd \"$HOME\" && {script}"),
            "_",
        ])
        .args(args);
        run_with_stdin(&mut cmd, stdin)
    }
}

fn admin_dir() -> Result<PathBuf> {
    let dir = std::env::temp_dir().join(format!("worki-admin-{}", current_user()));
    std::fs::create_dir_all(&dir)?;
    crate::os::set_mode(&dir, crate::os::Mode::Private)?;
    Ok(dir)
}

/// Writes an executable only the owner can read, write or run.
fn write_private(path: &Path, contents: &str) -> Result<PathBuf> {
    std::fs::write(path, contents)?;
    crate::os::set_mode(path, crate::os::Mode::PrivateExecutable)?;
    Ok(path.to_path_buf())
}

impl MacUser {
    /// A plain folder has no `.git` to layer read-only parts onto, so the agent gets all of it.
    /// worki never runs git there, so nothing the agent writes runs as you through worki.
    fn grant_folder(&self, folder: &Path) -> Result<()> {
        let folder = canonical(folder)?;
        if !folder.is_dir() {
            bail!("{} is not a folder", folder.display());
        }
        if let Some(home) = std::env::var_os("HOME").map(PathBuf::from) {
            if canonical(&home).is_ok_and(|h| h.starts_with(&folder)) {
                bail!("{} holds your home folder", folder.display());
            }
        }
        ACL.confine(std::slice::from_ref(&folder), &self.user)?;
        ACL.grant_tree(&folder, &[&self.user, &self.human], Access::Full)?;
        platform::record_folder(&self.user, &folder)
    }

    fn folder_checks(&self, folder: &Path) -> Vec<Check> {
        vec![
            Check::new(
                "access",
                self.can_write(folder),
                format!("{} can work in this folder", self.user),
                format!("{} can't work in this folder", self.user),
            )
            .fix_if_failed(Fix::GrantAccess),
            self.confined_check(
                &[folder.parent().unwrap_or(Path::new(""))],
                "the project folder is",
            ),
        ]
    }

    /// Fails when the agent can list any of `outside`; `reachable` says what it may reach.
    fn confined_check(&self, outside: &[&Path], reachable: &str) -> Check {
        let leaks: Vec<String> = outside
            .iter()
            .filter(|p| !p.as_os_str().is_empty() && self.can_list(p))
            .map(|p| p.display().to_string())
            .collect();
        Check::new(
            "confined",
            leaks.is_empty(),
            format!("Your other files are hidden from {}", self.user),
            format!("Your other files are not hidden from {}", self.user),
        )
        .detail(if leaks.is_empty() {
            format!("Only {reachable} reachable.")
        } else {
            format!("{} can list: {}", self.user, leaks.join(", "))
        })
        .fix_if_failed(Fix::GrantAccess)
    }
}

/// The `.git/worktrees/<name>` folder a linked worktree's `.git` file points to.
fn worktree_admin_dir(worktree: &Path) -> Result<PathBuf> {
    let gitfile = std::fs::read_to_string(worktree.join(".git"))
        .with_context(|| format!("{} is not a linked worktree", worktree.display()))?;
    let dir = crate::gitfile_target(&gitfile)
        .with_context(|| format!("unexpected .git file in {}", worktree.display()))?;
    canonical(&worktree.join(dir))
}
