use super::*;

pub(super) fn rand_u64() -> u64 {
    use std::hash::{BuildHasher, Hasher};
    let mut h = std::collections::hash_map::RandomState::new().build_hasher();
    h.write_u128(
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map_or(0, |d| d.as_nanos()),
    );
    h.finish()
}

impl Backend for Ssh {
    fn isolation(&self) -> Isolation {
        Isolation::Ssh {
            host: self.target.host.clone(),
            user: self.target.user.clone(),
            port: self.target.port,
            keep_alive: self.keep_alive,
        }
    }

    fn launch(&self, req: &LaunchRequest) -> Result<Launch> {
        let env_path = self.stage_env(&req.env)?;
        let shell_flags = if req.interactive { "-l -i" } else { "-l" };
        let run = match &req.command {
            Some(command) => format!(
                "exec \"${{SHELL:-/bin/sh}}\" {shell_flags} -c {}",
                shell_quote(command)
            ),
            None => "exec \"${SHELL:-/bin/sh}\" -l".to_owned(),
        };
        let cwd = req.cwd.to_string_lossy();
        let inner = format!(
            "cd {} || exit 1; set -a; . {env}; set +a; rm -f {env}; {run}",
            shell_quote(&cwd),
            env = shell_quote(&env_path),
        );

        if let Some(session) = req
            .session
            .as_ref()
            .filter(|_| self.keep_alive && !req.interactive && req.stdin)
        {
            return self.start_chat(session, &cwd, &inner);
        }
        let Some(session) = req
            .session
            .as_ref()
            .filter(|_| self.keep_alive && req.interactive)
        else {
            if req.interactive {
                return Ok(self.interactive_launch(&inner, home_dir()));
            }
            return Ok(self.piped_launch(&remote_sh(&inner, &[])));
        };

        self.install_tmux()?;
        let script = format!(
            "{}; exec tmux -L {TMUX_SOCKET} attach-session -t {}",
            tmux_start(session, &cwd, &format!("{PATH_PRELUDE}{inner}"), None),
            shell_quote(&tmux_name(&session.id)),
        );
        Ok(self.interactive_launch(&script, home_dir()))
    }

    fn grant_access(&self, _ws: &Workspace) -> Result<()> {
        Ok(())
    }

    fn ready(&self) -> Result<()> {
        match self.connect_error() {
            None => Ok(()),
            Some(e) => bail!("can't connect to {}: {e}", self.name()),
        }
    }

    fn provision(&self) -> Result<()> {
        self.ready()?;
        if self.keep_alive {
            self.install_tmux()?;
        }
        Ok(())
    }

    fn doctor(&self, ws: Option<&Workspace>) -> Vec<Check> {
        let mut checks = Vec::new();
        let error = self.connect_error();
        checks.push(
            Check::new(
                "connect",
                error.is_none(),
                format!("worki can connect to {}", self.name()),
                format!("worki can't connect to {}", self.name()),
            )
            .detail(match &error {
                None => "Uses your ~/.ssh/config and keys; the connection is shared by all sessions.".to_owned(),
                Some(e) if has_password(&self.target) => format!("{e}\nCheck the user name, port and password in the project settings."),
                Some(e) => format!(
                    "{e}\nworki can't answer prompts here: use a key (ssh-agent or a key without passphrase) or store a password in the project settings."
                ),
            }),
        );
        if error.is_some() {
            return checks;
        }
        let git = !ws.is_some_and(Workspace::is_folder) && self.has("git");
        if !ws.is_some_and(Workspace::is_folder) {
            checks.push(Check::new(
                "git",
                git,
                format!("git is installed on {}", self.name()),
                format!("git is not installed on {}", self.name()),
            ));
        }
        if self.keep_alive {
            let tmux = self.has("tmux");
            checks.push(
                Check::new(
                    "tmux",
                    tmux,
                    format!("tmux is installed on {}", self.name()),
                    format!("tmux is not installed on {}", self.name()),
                )
                .detail(if tmux {
                    "Sessions keep running on the host when worki quits or the connection drops."
                } else {
                    "Needed to keep sessions alive. worki installs it with the host's package manager (root or passwordless sudo)."
                })
                .fix_if_failed(Fix::Provision),
            );
        }
        match ws {
            Some(ws) if ws.is_folder() => {
                let path = ws.repo.to_string_lossy();
                let found = self
                    .sh("test -d \"$1\"", &[&path], None)
                    .is_ok_and(|o| o.status.success());
                checks.push(Check::new(
                    "repo",
                    found,
                    format!("The folder exists at {path}"),
                    format!("There is no folder at {path}"),
                ));
            }
            Some(ws) => {
                let repo = ws.repo.to_string_lossy();
                let found = git
                    && self
                        .sh(
                            "git -C \"$1\" rev-parse --git-dir >/dev/null 2>&1",
                            &[&repo],
                            None,
                        )
                        .is_ok_and(|o| o.status.success());
                checks.push(Check::new(
                    "repo",
                    found,
                    format!("The repository exists at {repo}"),
                    format!("There is no repository at {repo}"),
                ));
            }
            None => {}
        }
        checks
    }

    fn which(&self, command: &str) -> Option<String> {
        let out = self
            .sh(
                "exec \"${SHELL:-/bin/sh}\" -l -c 'command -v \"$0\"' \"$1\" 2>/dev/null",
                &[command],
                None,
            )
            .ok()?;
        String::from_utf8_lossy(&out.stdout)
            .lines()
            .rev()
            .map(str::trim)
            .find(|l| l.starts_with('/'))
            .map(str::to_owned)
    }

    fn home(&self) -> Option<PathBuf> {
        home_path(&self.sh("printf %s \"$HOME\"", &[], None).ok()?)
    }

    fn copy_home_files(&self, from_home: &Path, paths: &[PathBuf]) -> Result<()> {
        if paths.is_empty() {
            return Ok(());
        }
        for p in paths {
            ensure_relative(p)?;
        }
        let args = [Path::new("-C"), from_home, Path::new("-cf"), Path::new("-")];
        let tar = crate::os::command(
            &crate::os::tool("tar"),
            args.into_iter().chain(paths.iter().map(PathBuf::as_path)),
        )
        .env("COPYFILE_DISABLE", "1")
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .traced()
        .output()?;
        let tar = check_output(tar, "packing files")?;
        self.checked(
            "tar -xf - -C \"$HOME\" 2>&1 | grep -v 'Ignoring unknown extended header' >&2; exit 0",
            &[],
            Some(&tar.stdout),
            "copying files",
        )
        .map(drop)
    }

    fn read_home_file(&self, path: &Path) -> Result<Option<Vec<u8>>> {
        ensure_relative(path)?;
        let p = path.to_string_lossy();
        let out = self.sh(
            "[ -f \"$HOME/$1\" ] || exit 3; cat \"$HOME/$1\"",
            &[&p],
            None,
        )?;
        file_contents(out, &format!("reading {p} on {}", self.name()))
    }

    fn write_home_file(&self, path: &Path, data: &[u8]) -> Result<()> {
        ensure_relative(path)?;
        let p = path.to_string_lossy();
        self.checked(
            "umask 077 && mkdir -p \"$(dirname \"$HOME/$1\")\" && cat > \"$HOME/$1\"",
            &[&p],
            Some(data),
            &format!("writing {p}"),
        )
        .map(drop)
    }
}
