use super::*;

pub(super) const START_DOCKER: &str = if ENGINES_IN_VM {
    "Start Docker Desktop"
} else {
    "Start Docker (`systemctl --user start docker` when rootless)"
};

/// `exec` arguments (the same for sbx, docker and podman). Values of `env` stay in the CLI's own
/// environment (`-e KEY`), so they never show up in `ps`.
pub(super) fn exec_args(name: &str, req: &LaunchRequest) -> Vec<String> {
    let mut args = vec!["exec".to_string()];
    if req.interactive {
        args.push("-it".into());
    } else if req.stdin {
        args.push("-i".into());
    }
    args.extend(["-w".into(), container_path(&req.cwd)]);
    // Agents run as root in Docker and Podman containers; Claude Code only allows skipping
    // permission prompts as root when told it is in a sandbox.
    args.extend(["-e".into(), "IS_SANDBOX=1".into()]);
    for (key, _) in &req.env {
        args.extend(["-e".into(), key.clone()]);
    }
    args.push(name.into());
    args.push("bash".into());
    match &req.command {
        Some(command) => args.extend(["-lc".into(), command.clone()]),
        None => args.push("-l".into()),
    }
    args
}

impl Container {
    /// This engine's isolation with `image` (for sbx, the template new sandboxes start from).
    fn isolation_with(&self, image: Option<String>) -> Isolation {
        match self.engine {
            Engine::Sbx => Isolation::DockerSandbox { template: image },
            Engine::Docker => Isolation::Docker {
                image: image.unwrap_or_default(),
            },
            Engine::Podman => Isolation::Podman {
                image: image.unwrap_or_default(),
            },
            Engine::Apple => Isolation::AppleContainer {
                image: image.unwrap_or_default(),
            },
        }
    }
}

impl Container {
    fn sbx_copies(&self, tag: &str) -> Result<Vec<String>> {
        let listed = self.checked(["template", "ls", "--json"], "listing templates")?;
        Ok(sbx_cached_copies(&listed, tag))
    }

    fn remove_sbx_copies(&self, copies: &[String]) -> Result<()> {
        copies.iter().try_for_each(|copy| {
            let args = ["template", "rm", "--force", copy.as_str()];
            self.checked(args, &format!("removing the cached {copy}"))
                .map(drop)
        })
    }
}

impl Backend for Container {
    fn isolation(&self) -> Isolation {
        match self.engine {
            Engine::Sbx => self.isolation_with(self.template.clone()),
            _ => self.isolation_with(Some(self.image.clone())),
        }
    }

    fn launch(&self, req: &LaunchRequest) -> Result<Launch> {
        ensure_valid_env(&req.env)?;
        let (name, req) = match &self.bound {
            Some(b) => (
                b.name.clone(),
                LaunchRequest {
                    cwd: b.workdir.clone(),
                    ..req.clone()
                },
            ),
            None => (sandbox_name(&req.cwd), req.clone()),
        };
        Ok(Launch {
            program: self.engine.binary()?.display().to_string(),
            args: exec_args(&name, &req),
            env: req.env.clone(),
            clear_env: false,
            cwd: std::env::temp_dir(),
        })
    }

    /// Creates the worktree's environment if needed and makes sure it runs. Without a worktree
    /// there is nothing to do: environments are per worktree.
    fn grant_access(&self, ws: &Workspace) -> Result<()> {
        let Some(worktree) = &ws.worktree else {
            return Ok(());
        };
        let name = sandbox_name(worktree);
        if let Some(listed) = self.list()?.into_iter().find(|s| s.name == name) {
            self.ensure_running(&listed, Some(ws))?;
            let outdated = || {
                self.bound_to(&listed)
                    .made_with()
                    .is_some_and(|made| made != MadeWith::of(ws))
            };
            match ws.outdated {
                Outdated::Keep => return Ok(()),
                _ if !outdated() => return Ok(()),
                Outdated::Refuse => bail!(
                    "this worktree's {} was set up for other Claude Code sign-in, folders or \
                     resources than the project's now, and sessions still run in it. Close them, \
                     then start again",
                    self.engine.noun()
                ),
                Outdated::Replace => {}
            }
            self.remove_all(
                std::slice::from_ref(&name),
                &format!("replacing the {} with its new settings", self.engine.noun()),
            )?;
        }
        if !self.image_present() {
            bail!(
                "the image {} isn't available; open Isolation and run Set up",
                self.image
            );
        }
        let mounts = workspace_mounts(ws, worktree);
        self.create(&name, worktree, &mounts, ws)
    }

    fn save_template(&self, worktree: &Path, tag: &str) -> Result<Isolation> {
        crate::validate_image_ref(tag)?;
        let name = sandbox_name(worktree);
        let Some(listed) = self.list()?.into_iter().find(|l| l.name == name) else {
            bail!(
                "this worktree has no {} yet; start a session in it first",
                self.engine.noun()
            );
        };
        // sbx only saves stopped sandboxes; the next session starts it again.
        if self.engine == Engine::Sbx && listed.running {
            self.checked(["stop", name.as_str()], "stopping the sandbox")?;
        }
        let replaced = match self.engine {
            Engine::Sbx => self.sbx_copies(tag)?,
            _ => Vec::new(),
        };
        let args: Vec<&str> = match self.engine {
            Engine::Sbx => vec!["template", "save", &name, tag],
            _ => vec!["commit", &name, tag],
        };
        self.checked(
            &args,
            &format!("saving a snapshot of the {} as {tag}", self.engine.noun()),
        )?;
        self.remove_sbx_copies(&replaced).ok();
        Ok(self.isolation_with(Some(tag.to_owned())))
    }

    fn templates(&self) -> Result<Vec<String>> {
        let mut tags: Vec<String> = self
            .template_details()?
            .into_iter()
            .map(|t| t.name)
            .collect();
        tags.sort();
        tags.dedup();
        Ok(tags)
    }

    fn template_details(&self) -> Result<Vec<Template>> {
        if self.engine.binary().is_err() || !self.engine_running() {
            return Ok(Vec::new());
        }
        let tags = match self.engine {
            Engine::Sbx => parse_template_listing(
                &self.checked(["template", "ls", "--json"], "listing templates")?,
            ),
            Engine::Apple => parse_apple_image_listing(
                &self.checked(["image", "ls", "--format", "json"], "listing images")?,
            ),
            _ => self
                .checked(
                    [
                        "image",
                        "ls",
                        "--format",
                        "{{.Repository}}:{{.Tag}}\t{{.CreatedAt}}\t{{.Size}}",
                    ],
                    "listing images",
                )?
                .lines()
                .map(str::trim)
                .filter(|l| !l.is_empty() && !l.contains("<none>"))
                .map(|l| {
                    let mut fields = l.split('\t');
                    Template {
                        name: fields.next().unwrap_or_default().to_owned(),
                        created: fields.next().and_then(parse_created),
                        size: fields.next().and_then(parse_size),
                    }
                })
                .collect(),
        };
        Ok(tags
            .into_iter()
            .map(|t| Template {
                name: short_image_name(&t.name),
                ..t
            })
            .filter(|t| self.engine != Engine::Sbx || !sbx_internal(&t.name))
            .collect())
    }

    fn delete_template(&self, tag: &str) -> Result<()> {
        crate::validate_image_ref(tag)?;
        let removing = format!("removing the snapshot {tag}");
        if self.engine != Engine::Sbx {
            return self.checked(["image", "rm", tag], &removing).map(drop);
        }
        self.remove_sbx_copies(&self.sbx_copies(tag)?)?;
        self.checked(["template", "rm", "--force", tag], &removing)
            .map(drop)
    }

    fn release(&self, ws: &Workspace) -> Result<()> {
        let Some(worktree) = &ws.worktree else {
            return Ok(());
        };
        let name = sandbox_name(worktree);
        let names: Vec<String> = self
            .list()?
            .into_iter()
            .filter(|l| l.name == name || l.workdir.as_deref() == Some(worktree.as_path()))
            .map(|l| l.name)
            .collect();
        self.remove_all(&names, &format!("removing the {}", self.engine.noun()))
    }

    fn shutdown(&self) -> Result<()> {
        let in_use = lifecycle::in_use();
        if in_use.is_empty() || self.engine.binary().is_err() || !self.engine_running() {
            return Ok(());
        }
        let running: Vec<String> = self
            .list()?
            .into_iter()
            .filter(|s| s.running && in_use.contains(&s.name))
            .map(|s| s.name)
            .collect();
        if running.is_empty() {
            return Ok(());
        }
        let mut args = vec!["stop"];
        if self.engine != Engine::Sbx {
            args.extend(["-t", "3"]);
        }
        args.extend(running.iter().map(String::as_str));
        self.checked(&args, &format!("stopping {}s", self.engine.noun()))
            .map(drop)
    }

    /// Removes the environments of every worktree inside the project's repository or worktree
    /// folder, including worktrees deleted outside worki.
    fn forget_project(&self, ws: &Workspace) -> Result<()> {
        let names: Vec<String> = self
            .list()?
            .into_iter()
            .filter(|l| {
                l.workdir
                    .as_ref()
                    .is_some_and(|w| w.starts_with(&ws.repo) || w.starts_with(&ws.worktree_root))
            })
            .map(|l| l.name)
            .collect();
        self.remove_all(&names, &format!("removing {}s", self.engine.noun()))
    }

    /// Removes every environment worki created with this engine.
    fn remove(&self, _workspaces: &[Workspace]) -> Result<()> {
        let names: Vec<String> = self.list()?.into_iter().map(|s| s.name).collect();
        self.remove_all(&names, &format!("removing {}s", self.engine.noun()))
    }

    fn ready(&self) -> Result<()> {
        self.engine.binary()?;
        if self.engine != Engine::Sbx && !self.engine_running() {
            bail!(
                "{} isn't running; open Isolation to start it",
                self.engine.display()
            );
        }
        Ok(())
    }

    /// Starts the engine (sbx daemon, Podman machine).
    fn provision(&self) -> Result<()> {
        match self.engine {
            Engine::Sbx => {
                if !self.engine_running() {
                    self.checked(["daemon", "start"], "starting the sandbox daemon")?;
                }
                if !self.sbx_policy_set() {
                    self.checked(
                        ["--no-input", "policy", "init", "balanced"],
                        "setting up the network policy",
                    )?;
                }
                Ok(())
            }
            Engine::Podman if ENGINES_IN_VM => self
                .checked(["machine", "start"], "starting the Podman machine")
                .map(drop),
            Engine::Podman => {
                bail!("Podman doesn't answer. Run `podman info` in a terminal to see why.")
            }
            Engine::Apple => {
                let status = match self.apple_status() {
                    Some(status) => status,
                    None => {
                        self.checked(
                            ["system", "start", "--disable-kernel-install"],
                            "starting the container services",
                        )?;
                        self.apple_status().unwrap_or(Value::Null)
                    }
                };
                if !apple_kernel_installed(&status) {
                    self.checked(
                        ["system", "kernel", "set", "--recommended"],
                        "installing the Linux kernel for containers",
                    )?;
                }
                Ok(())
            }
            Engine::Docker => bail!("{}, then re-run the checks.", START_DOCKER),
        }
    }

    /// Builds worki's default agent image from the bundled Containerfile, streaming the build
    /// output (it takes minutes on a fresh machine).
    fn build_image(&self, log: &mut dyn FnMut(String)) -> Result<()> {
        if self.engine == Engine::Sbx || self.image != DEFAULT_CONTAINER_IMAGE {
            bail!("only worki's own image ({DEFAULT_CONTAINER_IMAGE}) is built here");
        }
        let stamp = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|d| d.as_nanos())
            .unwrap_or(0);
        let dir = std::env::temp_dir().join(format!("worki-image-{}-{stamp}", std::process::id()));
        std::fs::create_dir_all(&dir)?;
        let file = dir.join("Containerfile");
        std::fs::write(&file, AGENT_CONTAINERFILE)?;
        let mut args = vec!["build".to_string()];
        if matches!(self.engine, Engine::Docker | Engine::Apple) {
            args.push("--progress=plain".into());
        }
        args.extend([
            "-t".into(),
            DEFAULT_CONTAINER_IMAGE.into(),
            "-f".into(),
            file.display().to_string(),
            dir.display().to_string(),
        ]);
        let result = stream_lines(self.command()?.args(&args), log);
        std::fs::remove_dir_all(&dir).ok();
        result.context("building the agent image")
    }

    fn doctor(&self, _ws: Option<&Workspace>) -> Vec<Check> {
        self.checks()
    }

    /// Bound to an environment: looked up inside it. Otherwise only what the image ships is known.
    fn which(&self, command: &str) -> Option<String> {
        if self.bound.is_none() {
            let ships = self.image == DEFAULT_CONTAINER_IMAGE && command == "claude";
            return ships.then(|| format!("in the `{}` image", self.image));
        }
        let out = self
            .sh(r#"bash -lc 'command -v "$1"' _ "$1""#, &[command], None)
            .ok()?;
        command_path(&out)
    }

    fn home(&self) -> Option<PathBuf> {
        self.bound
            .as_ref()
            .and_then(|_| self.sh(r#"printf %s "$HOME""#, &[], None).ok())
            .and_then(|out| home_path(&out))
            .or_else(|| Some(self.engine.default_home().into()))
    }

    fn instances(&self) -> Result<Vec<Box<dyn Backend>>> {
        if self.bound.is_some() {
            return Ok(vec![Box::new(self.clone())]);
        }
        let mut out: Vec<Box<dyn Backend>> = Vec::new();
        for listed in self.list()? {
            self.ensure_running(&listed, None)?;
            out.push(Box::new(self.bound_to(&listed)));
        }
        Ok(out)
    }

    fn instance_for(&self, ws: &Workspace) -> Option<Box<dyn Backend>> {
        let listed = self.listed(ws)?;
        self.ensure_running(&listed, Some(ws)).ok()?;
        Some(Box::new(self.bound_to(&listed)))
    }

    fn instance_exists(&self, ws: &Workspace) -> bool {
        ws.worktree.is_none() || self.listed(ws).is_some()
    }

    fn instance_stopped(&self, ws: &Workspace) -> bool {
        self.listed(ws).is_some_and(|l| !l.running)
    }

    fn read_only_home_paths(&self, paths: &[PathBuf]) -> Vec<PathBuf> {
        let args: Vec<String> = paths.iter().map(|p| p.display().to_string()).collect();
        let args: Vec<&str> = args.iter().map(String::as_str).collect();
        let script = r#"for p; do t="$p"; while [ ! -e "$t" ] && [ "$t" != . ]; do t=$(dirname "$t"); done; [ -w "$t" ] || printf '%s\n' "$p"; done"#;
        self.sh(script, &args, None)
            .map(|out| {
                String::from_utf8_lossy(&out.stdout)
                    .lines()
                    .map(PathBuf::from)
                    .collect()
            })
            .unwrap_or_default()
    }

    /// Streams a tar of the host files into `tar -x` inside the environment's home.
    fn copy_home_files(&self, from_home: &Path, paths: &[PathBuf]) -> Result<()> {
        for p in paths {
            ensure_relative(p)?;
        }
        if paths.is_empty() {
            return Ok(());
        }
        let mut pack = pack_home_files(from_home, paths);
        let out = self.sh(
            "tar -xf - --no-same-owner",
            &[],
            Some(Box::new(move |stdin| {
                let mut pack = pack
                    .stdout(Stdio::piped())
                    .stderr(Stdio::null())
                    .traced()
                    .spawn()?;
                std::io::copy(&mut pack.stdout.take().expect("piped"), stdin)?;
                pack.wait()?;
                Ok(())
            })),
        )?;
        check_output(out, &format!("copying into the {}", self.engine.noun())).map(drop)
    }

    fn read_home_file(&self, path: &Path) -> Result<Option<Vec<u8>>> {
        ensure_relative(path)?;
        let out = self.sh(READ_FILE_SCRIPT, &[&path.to_string_lossy()], None)?;
        file_contents(out, &format!("reading {}", path.display()))
    }

    fn write_home_file(&self, path: &Path, data: &[u8]) -> Result<()> {
        ensure_relative(path)?;
        let data = data.to_vec();
        let out = self.sh(
            WRITE_FILE_SCRIPT,
            &[&path.to_string_lossy()],
            Some(Box::new(move |stdin| {
                std::io::Write::write_all(stdin, &data)
            })),
        )?;
        check_output(out, &format!("writing {}", path.display())).map(drop)
    }
}
