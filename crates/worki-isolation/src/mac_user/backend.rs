use super::*;
use crate::protected::{linked_git_files, worktree_config, Protected};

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
            platform::own(&worktree_config(&admin)?)?;
            for file in linked_git_files(&worktree, &admin) {
                if file.exists() {
                    ACL.deny_modify(&file, user)?;
                }
            }
            let protected = Protected::of(&worktree, &ws.protected)?;
            platform::protect(user, &worktree, &protected)?;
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

    fn may_have_run_in(&self, ws: &Workspace) -> Result<bool> {
        let main_checkout = ws
            .worktree
            .as_ref()
            .is_some_and(|w| crate::same_dir(w, &ws.repo));
        Ok(self.user_exists() && (ws.is_folder() || !main_checkout))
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

    /// Grants read-only access to the install (see [`install_of`]) and links it into
    /// `~/.local/bin`, which the agent's `.zprofile` puts on PATH.
    fn share_host_executable(&self, name: &str, host_path: &Path) -> Result<()> {
        ensure_relative(Path::new(name))?;
        let resolved = canonical(host_path)?;
        let install = install_of(&resolved, dirs::home_dir().as_deref())?;
        let mut shared = vec![host_path.to_path_buf(), install.clone()];
        shared.dedup();
        ACL.confine(&shared, &self.user)?;
        ACL.grant_tree(&install, &[&self.user], Access::ReadOnly)?;
        platform::shared_install(&self.user, &shared)?;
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
