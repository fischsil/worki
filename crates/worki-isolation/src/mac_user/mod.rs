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

impl Backend for MacUser {
    fn isolation(&self) -> Isolation {
        Isolation::MacUser {
            user: self.user.clone(),
        }
    }

    /// `sudo` resets the environment, so variables are handed over by name through
    /// `--preserve-env` from sudo's own (otherwise empty) environment. Values never appear in
    /// argv, where other users could read them with `ps`.
    fn launch(&self, req: &LaunchRequest) -> Result<Launch> {
        ensure_valid_env(&req.env)?;
        let mut args: Vec<String> = vec!["-n".into(), "-u".into(), self.user.clone(), "-H".into()];
        if !req.env.is_empty() {
            let names: Vec<&str> = req.env.iter().map(|(k, _)| k.as_str()).collect();
            args.push(format!("--preserve-env={}", names.join(",")));
        }
        args.push("--".into());
        args.extend(platform::sandbox(&self.user, &req.cwd));
        args.push(AGENT_SHELL.into());
        args.extend(shell_args(req));

        let mut env = req.env.clone();
        env.push(("PATH".into(), SYSTEM_PATH.into()));
        Ok(Launch {
            program: "/usr/bin/sudo".into(),
            args,
            env,
            clear_env: true,
            cwd: req.cwd.clone(),
        })
    }

    /// Confines the agent to the assigned worktree plus what git needs from the repository:
    /// read access to `.git`, write access only where commits land and to the worktree's own
    /// admin folder. `config` and `hooks` stay read-only so nothing the agent writes runs as you.
    fn grant_access(&self, ws: &Workspace) -> Result<()> {
        let user = &self.user;
        if ws.is_folder() {
            return self.grant_folder(&ws.repo);
        }
        let git_dir = canonical(&ws.repo.join(".git"))?;
        if !git_dir.is_dir() {
            bail!("{} has no .git folder", ws.repo.display());
        }
        platform::revoke_legacy_grants(&self.user, ws)?;

        let linked = match &ws.worktree {
            Some(worktree) => {
                let worktree = linked_worktree(&ws.repo, worktree)?;
                let admin = worktree_admin_dir(&worktree)?;
                Some((worktree, admin))
            }
            None => None,
        };
        let mut targets = vec![git_dir.clone()];
        targets.extend(linked.as_ref().map(|(worktree, _)| worktree.clone()));
        ACL.confine(&targets, user)?;

        ACL.grant_tree(&git_dir, &[user], Access::ReadOnly)?;
        for sub in ["objects", "refs", "logs"] {
            let dir = git_dir.join(sub);
            std::fs::create_dir_all(&dir)?;
            ACL.grant_tree(&dir, &[user, &self.human], Access::Full)?;
        }
        let fetch_head = git_dir.join("FETCH_HEAD");
        if !fetch_head.exists() {
            std::fs::write(&fetch_head, "")?;
        }
        ACL.grant_file(&fetch_head, user, Access::ReadWriteFile)?;

        if let Some((worktree, admin)) = linked {
            for dir in [&worktree, &admin] {
                ACL.grant_tree(dir, &[user, &self.human], Access::Full)?;
            }
            // These files tell git where the repository lives; rewriting them could point your
            // own git at config the agent controls.
            for pointer in [
                worktree.join(".git"),
                admin.join("gitdir"),
                admin.join("commondir"),
            ] {
                if pointer.exists() {
                    ACL.deny_modify(&pointer, user)?;
                }
            }
        }
        Ok(())
    }

    fn prepare(&self) -> Result<()> {
        if !self.is_prepared() {
            self.agent_git(&["--add", "safe.directory", "*"])
                .context("configure git safe.directory for the agent user")?;
        }
        let keys: &[&str] = if Path::new(SYSTEM_GIT).exists() {
            &["user.name", "user.email"]
        } else {
            &[]
        };
        for &key in keys {
            let mine = Command::new(SYSTEM_GIT)
                .args(["config", "--global", "--get", key])
                .traced()
                .output()?;
            let value = String::from_utf8_lossy(&mine.stdout).trim().to_owned();
            if !value.is_empty()
                && self
                    .agent_git(&["--get", key])
                    .unwrap_or_default()
                    .is_empty()
            {
                self.agent_git(&[key, &value]);
            }
        }
        self.write_home_file(Path::new(".worki/profile.sh"), AGENT_PROFILE.as_bytes())?;
        let out = self.sh(
            r#"touch "$2" && { grep -qF "$1" "$2" || printf '\n%s\n' "$1" >> "$2"; }"#,
            &[SOURCE_PROFILE, PROFILE_FILE],
            None,
        )?;
        check_output(out, &format!("updating {PROFILE_FILE}")).map(drop)
    }

    fn provision(&self) -> Result<()> {
        run_admin(
            &["setup", &self.human, &self.user],
            &format!("worki wants to create the agent user “{}”.", self.user),
        )?;
        self.prepare()
    }

    /// Permissions go first: once the account is deleted, its entries can no longer be named.
    fn remove(&self, workspaces: &[Workspace]) -> Result<()> {
        if !self.user_exists() {
            return vault::delete(&self.vault_key());
        }
        if let Some(home) = std::env::var_os("HOME").map(PathBuf::from) {
            ACL.purge_routes(&home, &self.user)?;
        }
        for ws in workspaces {
            for path in [ws.repo.join(".git"), ws.worktree_root.clone()] {
                if path.exists() {
                    ACL.purge(&path, &self.user, true)?;
                }
            }
            for dir in ws.repo.ancestors().chain(ws.worktree_root.ancestors()) {
                if dir.exists() {
                    ACL.purge_routes(dir, &self.user)?;
                }
            }
        }
        vault::delete(&self.vault_key())?;
        platform::remove_account(&self.user, || self.user_exists())
    }

    fn capabilities(&self) -> Capabilities {
        Capabilities {
            share_host_install: true,
            install: true,
        }
    }

    /// Removes the agent user's entries on the project's repository and worktree folder and
    /// everything below. Shared parent folders keep theirs: other projects still route through.
    fn forget_project(&self, ws: &Workspace) -> Result<()> {
        if !self.user_exists() {
            return Ok(());
        }
        for dir in [&ws.repo, &ws.worktree_root] {
            if dir.exists() {
                ACL.purge_routes(dir, &self.user)?;
                ACL.purge(dir, &self.user, false)?;
            }
        }
        platform::forget_folders_in(&self.user, &ws.repo)?;
        Ok(())
    }

    fn ready(&self) -> Result<()> {
        if !self.user_exists() {
            bail!("User Isolation isn't set up: the user {} doesn't exist. Open Isolation to set it up or choose None.", self.user);
        }
        if !self.can_sudo() {
            bail!("User Isolation isn't set up: you can't run commands as {} (the sudoers rule is missing). Open Isolation to fix it.", self.user);
        }
        Ok(())
    }

    fn exists(&self) -> bool {
        self.user_exists()
    }

    fn which(&self, command: &str) -> Option<String> {
        self.sudo_output(&[
            AGENT_SHELL,
            "-l",
            "-i",
            "-c",
            "command -v \"$1\"",
            "_",
            command,
        ])
        .and_then(|o| command_path(&o))
    }

    fn home(&self) -> Option<PathBuf> {
        home_path(&self.sudo_output(&[crate::os::sh().as_str(), "-c", "echo \"$HOME\""])?)
    }

    /// Grants read-only access to the install (the directory holding the resolved binary, so
    /// self-updates that add versions next to it stay readable) and links it into
    /// `~/.local/bin`, which the agent's `.zprofile` puts on PATH.
    fn share_host_executable(&self, name: &str, host_path: &Path) -> Result<()> {
        ensure_relative(Path::new(name))?;
        let resolved = canonical(host_path)?;
        let install_dir = resolved
            .parent()
            .context("executable has no parent folder")?
            .to_path_buf();
        ACL.confine(&[host_path.to_path_buf(), install_dir.clone()], &self.user)?;
        ACL.grant_tree(&install_dir, &[&self.user], Access::ReadOnly)?;
        platform::shared_install(&self.user, &[host_path.to_path_buf(), install_dir])?;
        let out = self.sh(
            r#"mkdir -p .local/bin && ln -sfn "$1" ".local/bin/$2""#,
            &[&host_path.to_string_lossy(), name],
            None,
        )?;
        check_output(out, "linking the executable").map(drop)
    }

    /// Streams a tar of the files from the human side into a tar extracting as the agent user,
    /// so neither side needs access to the other's home.
    fn copy_home_files(&self, from_home: &Path, paths: &[PathBuf]) -> Result<()> {
        for p in paths {
            ensure_relative(p)?;
        }
        if paths.is_empty() {
            return Ok(());
        }
        let mut pack = pack_home_files(from_home, paths)
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .traced()
            .spawn()
            .context("tar")?;
        let tar_out = pack.stdout.take().context("tar stdout")?;
        let unpack = self
            .sudo()
            .args([
                crate::os::sh().as_str(),
                "-c",
                r#"cd "$HOME" && /usr/bin/tar --no-acls --no-xattrs --no-same-owner -xf -"#,
            ])
            .stdin(tar_out)
            .stderr(Stdio::piped())
            .traced()
            .output()?;
        // Unreadable or dangling entries make the packing tar exit non-zero but still archive the
        // rest; a partial copy is more useful than none, so only the unpacking side is fatal.
        pack.wait()?;
        check_output(unpack, "writing the agent user's files").map(drop)
    }

    fn read_home_file(&self, path: &Path) -> Result<Option<Vec<u8>>> {
        ensure_relative(path)?;
        let out = self.sh(READ_FILE_SCRIPT, &[&path.to_string_lossy()], None)?;
        file_contents(out, &format!("reading {}", path.display()))
    }

    fn write_home_file(&self, path: &Path, data: &[u8]) -> Result<()> {
        ensure_relative(path)?;
        let out = self.sh(WRITE_FILE_SCRIPT, &[&path.to_string_lossy()], Some(data))?;
        check_output(out, &format!("writing {}", path.display())).map(drop)
    }

    #[allow(clippy::too_many_lines)]
    fn doctor(&self, ws: Option<&Workspace>) -> Vec<Check> {
        let mut checks = Vec::new();
        let exists = self.user_exists();
        checks.push(
            Check::new(
                "user",
                exists,
                format!("Agent user {} exists", self.user),
                format!("Agent user {} does not exist", self.user),
            )
            .fix_if_failed(Fix::Provision),
        );
        if !exists {
            return checks;
        }

        let sudo = self.can_sudo();
        checks.push(
            Check::new(
                "sudo",
                sudo,
                format!("You can run commands as {}", self.user),
                format!("You can't run commands as {}", self.user),
            )
            .detail(if sudo {
                "Passwordless via /etc/sudoers.d/worki"
            } else {
                "The sudoers rule is missing"
            })
            .fix_if_failed(Fix::Provision),
        );
        if !sudo {
            return checks;
        }

        let group = Command::new("/usr/bin/id")
            .args(["-gn", &self.user])
            .traced()
            .output()
            .map(|o| String::from_utf8_lossy(&o.stdout).trim().to_owned())
            .unwrap_or_default();
        checks.push(
            Check::new(
                "group",
                group == AGENT_GROUP,
                format!("{} has its own group", self.user),
                format!("{} shares your group ({group})", self.user),
            )
            .detail(if group == AGENT_GROUP {
                format!("Primary group {AGENT_GROUP}.")
            } else {
                format!("Members of {group} can read your home folder. Set up moves {} to {AGENT_GROUP}.", self.user)
            })
            .fix_if_failed(Fix::Provision),
        );
        checks.push(
            Check::new(
                "prepared",
                self.is_prepared(),
                "Agent git config is set up",
                "Agent git config is missing",
            )
            .fix_if_failed(Fix::Prepare),
        );
        checks.extend(platform::checks(self));

        match ws {
            Some(ws) if ws.is_folder() => checks.extend(self.folder_checks(&ws.repo)),
            Some(ws) => {
                let objects = ws.repo.join(".git/objects");
                let ok = self.can_write(&objects) && !self.can_write(&ws.repo.join(".git/config"));
                checks.push(
                Check::new(
                    "access",
                    ok,
                    format!("{} can commit to this repository", self.user),
                    format!("{} can't commit to this repository", self.user),
                )
                .detail(
                    "Write access to .git objects and refs only; config and hooks stay read-only.",
                )
                .fix_if_failed(Fix::GrantAccess),
            );
                checks.push(self.confined_check(
                    &[ws.repo.as_path(), ws.repo.parent().unwrap_or(Path::new(""))],
                    "assigned worktrees and the repository's .git are",
                ));
            }
            None => {}
        }
        if let Some(home) = std::env::var_os("HOME").map(PathBuf::from) {
            let exposed: Vec<&str> = [".gitconfig", ".zshrc", ".bashrc", ".npmrc", ".config"]
                .into_iter()
                .filter(|f| home.join(f).exists() && self.can_read(&home.join(f)))
                .collect();
            checks.push(
                Check::new(
                    "home",
                    exposed.is_empty(),
                    format!("Your home folder is protected from {}", self.user),
                    format!("Your home folder is not protected from {}", self.user),
                )
                .detail(if exposed.is_empty() {
                    "Checked common dotfiles.".to_string()
                } else {
                    format!("{} can read: {}", self.user, exposed.join(", "))
                })
                .fix_if_failed(Fix::GrantAccess),
            );
        }
        checks
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn isolated_agents_need_a_linked_worktree() {
        let dir = tempfile::tempdir().unwrap();
        let repo = dir.path().join("repo");
        let wt = dir.path().join("wt");
        std::fs::create_dir_all(&repo).unwrap();
        std::fs::create_dir_all(&wt).unwrap();
        let err = linked_worktree(&repo, &repo.join(".")).unwrap_err();
        assert!(err.to_string().contains("only runs agents in worktrees"));
        assert_eq!(
            linked_worktree(&repo, &wt).unwrap(),
            wt.canonicalize().unwrap()
        );
    }

    fn backend() -> MacUser {
        MacUser {
            user: "_worki_test_no_such_user".into(),
            human: "me".into(),
        }
    }

    #[test]
    fn rejects_env_names_that_could_smuggle_options() {
        let req = LaunchRequest {
            cwd: "/w".into(),
            command: None,
            interactive: true,
            stdin: false,
            env: vec![("A,LD_PRELOAD".into(), "x".into())],
            session: None,
        };
        assert!(backend().launch(&req).is_err());
    }
}
