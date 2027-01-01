use super::*;

/// The environments this process created or started, the only ones it stops on quitting: a
/// debug build and a release can run side by side.
static IN_USE: Mutex<BTreeSet<String>> = Mutex::new(BTreeSet::new());

static CREATING: Mutex<()> = Mutex::new(());

fn mark_in_use(name: &str) {
    IN_USE.lock().unwrap().insert(name.to_owned());
}

pub(super) fn in_use() -> BTreeSet<String> {
    IN_USE.lock().unwrap().clone()
}

impl Container {
    /// Force-removes the named environments.
    pub(super) fn remove_all(&self, names: &[String], what: &str) -> Result<()> {
        if names.is_empty() {
            return Ok(());
        }
        let force = if self.engine == Engine::Sbx {
            "--force"
        } else {
            "-f"
        };
        let args = ["rm", force]
            .into_iter()
            .chain(names.iter().map(String::as_str));
        self.checked(args, what)?;
        for name in names {
            self.clear_pins(name);
        }
        Ok(())
    }

    /// The listing of `ws`'s worktree's environment, if it has one.
    pub(super) fn listed(&self, ws: &Workspace) -> Option<Listed> {
        let name = sandbox_name(ws.worktree.as_ref()?);
        self.list().ok()?.into_iter().find(|l| l.name == name)
    }

    pub(super) fn list(&self) -> Result<Vec<Listed>> {
        let all = match self.engine {
            Engine::Sbx => {
                parse_sbx_listing(&self.checked(["ls", "--json"], "listing sandboxes")?)?
            }
            Engine::Apple => parse_apple_listing(
                &self.checked(["ls", "-a", "--format", "json"], "listing containers")?,
            )?,
            _ => parse_ps_listing(&self.checked(
                [
                    "ps",
                    "-a",
                    "--filter",
                    &format!("name={NAME_PREFIX}"),
                    "--format",
                    "json",
                ],
                "listing containers",
            )?)?,
        };
        Ok(all
            .into_iter()
            .filter(|l| l.name.starts_with(NAME_PREFIX))
            .collect())
    }

    /// The worktree's environment with `mounts`, and from `ws`: the agents' folders and login
    /// folders, set for everything that runs inside, and the shared folder.
    pub(super) fn create(
        &self,
        name: &str,
        worktree: &Path,
        mounts: &[Mount],
        ws: &Workspace,
    ) -> Result<()> {
        mark_in_use(name);
        let mut mounts = mounts.to_vec();
        let mut env = Vec::new();
        let mut remapped = Vec::new();
        let agent_dirs = crate::BUILT_IN_AGENTS.iter().flat_map(|login| {
            [
                (
                    ws.agent_dirs.get(login.executable).map(PathBuf::as_path),
                    login.dir_env.name(),
                ),
                (
                    ws.logins.get(login.executable).map(PathBuf::as_path),
                    login.env,
                ),
            ]
        });
        for (mount, var) in writable_mounts(agent_dirs)? {
            env.push(format!("{var}={}", container_path(&mount.path)));
            mounts.push(mount);
        }
        let file_logins = crate::BUILT_IN_AGENTS
            .iter()
            .filter(|agent| ws.logins.contains_key(agent.executable))
            .filter_map(crate::BuiltInAgent::file_login_env);
        env.extend(file_logins.map(|(var, value)| format!("{var}={value}")));
        if let Some(shared) = &ws.shared_folder {
            std::fs::create_dir_all(shared)?;
            remapped.push(format!("{}:{PROJECT_FOLDER}", shared.display()));
            env.push(format!("{SHARED_FOLDER_ENV}={PROJECT_FOLDER}"));
        }
        env.push(format!("{RESOURCES_ENV}={}", resources_mark(ws.resources)));
        env.push(format!("{PROTECTED_ENV}={}", protected_mark(ws)));
        let resource_args = self.resource_args(ws.resources);
        let mut args: Vec<String> = Vec::new();
        match self.engine {
            Engine::Sbx => {
                // No `-q`: newer sbx versions turned agents into `create` subcommands that
                // reject it, and worki doesn't show sbx's progress output anyway.
                args.extend(["create", "--name", name].map(String::from));
                match &self.template {
                    Some(template) => args.extend([
                        "-t".into(),
                        template.clone(),
                        "--pull".into(),
                        "never".into(),
                    ]),
                    None => args.extend(["--pull", "missing"].map(String::from)),
                }
                for env in env {
                    args.extend(["--env".into(), env]);
                }
                args.extend(resource_args);
                args.push(self.image.clone());
                args.extend(mounts.iter().map(Mount::sbx_arg));
                args.extend(remapped);
            }
            _ => {
                args.extend(["run", "-d", "--name", name].map(String::from));
                args.extend(self.engine.mount_options().iter().map(|o| o.to_string()));
                args.extend([
                    "--label".into(),
                    format!("worki.workdir={}", worktree.display()),
                ]);
                self.clear_pins(name);
                for (i, m) in mounts.iter().enumerate() {
                    args.extend(["-v".into(), self.volume_arg(name, i, m)?]);
                }
                for mount in remapped {
                    args.extend(["-v".into(), mount]);
                }
                for env in env {
                    args.extend(["-e".into(), env]);
                }
                args.extend(resource_args);
                args.extend([
                    "-w".into(),
                    container_path(worktree),
                    self.image.clone(),
                    "sleep".into(),
                    "infinity".into(),
                ]);
            }
        }
        // Tidying up while another sandbox is made from the same image could break that one.
        let _creating = (self.engine == Engine::Sbx)
            .then(|| CREATING.lock().unwrap_or_else(|e| e.into_inner()));
        let created = self.checked(&args, &format!("creating the {}", self.engine.noun()));
        if created.is_err() {
            self.clear_pins(name);
        }
        match created {
            Ok(_) if self.engine == Engine::Sbx => {
                self.start(name)?;
                self.tidy_after_create(name).ok();
                Ok(())
            }
            Ok(_) => Ok(()),
            Err(e) if policy_missing(&format!("{e:#}")) => Err(no_policy()),
            // Created before but not found in the listing (e.g. the engine changed its output
            // format): use it rather than fail.
            Err(e) if already_exists(&e) => self.start(name),
            Err(e) => Err(e),
        }
    }

    /// A sandbox with Claude Code's folders of `claude` mounted and set, for signing an account in.
    pub(super) fn create_for_account(&self, name: &str, claude: &[(Mount, &str)]) -> Result<()> {
        let mut args: Vec<String> = ["create", "--name", name, "--pull", "missing"]
            .map(String::from)
            .into();
        for (mount, var) in claude {
            args.extend(["--env".into(), format!("{var}={}", mount.path.display())]);
        }
        args.push(self.image.clone());
        args.extend(claude.iter().map(|(mount, _)| mount.sbx_arg()));
        let _creating = CREATING.lock().unwrap_or_else(|e| e.into_inner());
        match self.checked(&args, "creating the sign-in sandbox") {
            Err(e) if policy_missing(&format!("{e:#}")) => Err(no_policy()),
            Err(e) => Err(e),
            Ok(_) => {
                self.tidy_after_create(name).ok();
                Ok(())
            }
        }
    }

    /// sbx has no `start`; its `exec` boots a stopped sandbox. Booting it here rather than in
    /// whatever runs in it first keeps the wait where the activity log says it is.
    pub(super) fn start(&self, name: &str) -> Result<()> {
        let args: &[&str] = match self.engine {
            Engine::Sbx => &["exec", name, "true"],
            _ => &["start", name],
        };
        let what = format!("starting the {}", self.engine.noun());
        self.checked(args, &what).map(drop)
    }

    /// Starts the listed environment if it isn't running, with the host folders `ws`'s worktree
    /// mounts made again first: git removes `.git/worktrees` with the last linked worktree, and
    /// engines won't start an environment whose mounted folder is gone.
    pub(super) fn ensure_running(&self, listed: &Listed, ws: Option<&Workspace>) -> Result<()> {
        mark_in_use(&listed.name);
        if let Some((ws, worktree)) = ws.and_then(|ws| Some((ws, ws.worktree.as_deref()?))) {
            workspace_mounts(ws, worktree)?;
        }
        if !listed.running {
            self.start(&listed.name)?;
        }
        Ok(())
    }

    /// `--cpus` and `-m` for creating an environment.
    pub(super) fn resource_args(&self, resources: Resources) -> Vec<String> {
        let mut args = Vec::new();
        if let Some(cpus) = resources.cpus {
            args.extend(["--cpus".into(), cpus.to_string()]);
        }
        let memory_gb = match self.engine {
            Engine::Apple => resources.memory_gb.or(Some(APPLE_MEMORY_GB)),
            _ => resources.memory_gb,
        };
        if let Some(gb) = memory_gb {
            args.extend(["-m".into(), format!("{gb}g")]);
        }
        args
    }

    /// What the bound environment was created with, or `None` when it can't be told.
    pub(super) fn made_with(&self) -> Option<MadeWith> {
        const MARK: &str = "worki-made-with:";
        // Claude Code's folders are first, where environments made before other agents had
        // folders recorded them, so they still read as made the same.
        let (claude, others) = crate::BUILT_IN_AGENTS.split_first()?;
        let vars: String = others
            .iter()
            .map(|l| l.env)
            .chain(others.iter().map(|l| l.dir_env.name()))
            .map(|var| format!(" \"${var}\""))
            .collect();
        let fields = "\\t%s".repeat(others.len() * 2);
        let script = format!(
            r#"bash -lc 'printf "\n{MARK}%s\t%s\t%s\t%s\t%s{fields}\n" "${}" "${}" "${SHARED_FOLDER_ENV}" "${RESOURCES_ENV}" "${PROTECTED_ENV}"{vars}'"#,
            claude.dir_env.name(),
            claude.env
        );
        let out = self
            .sh(&script, &[], None)
            .ok()
            .filter(|o| o.status.success())?;
        let stdout = String::from_utf8_lossy(&out.stdout);
        let mut fields = stdout
            .lines()
            .find_map(|l| l.strip_prefix(MARK))?
            .split('\t');
        let path = |f: Option<&str>| f.filter(|p| !p.is_empty()).map(PathBuf::from);
        let claude_dir = path(fields.next());
        let claude_login = path(fields.next());
        let shared_folder = path(fields.next()).is_some();
        let resources = parse_resources_mark(fields.next().unwrap_or_default());
        let protected = fields.next().unwrap_or_default().to_owned();
        let mut by_agent = |first: Option<PathBuf>| -> BTreeMap<String, PathBuf> {
            std::iter::once((claude, first))
                .chain(others.iter().map(|l| (l, path(fields.next()))))
                .filter_map(|(l, dir)| Some((l.executable.to_owned(), dir?)))
                .collect()
        };
        let logins = by_agent(claude_login);
        let agent_dirs = by_agent(claude_dir);
        Some(MadeWith {
            agent_dirs,
            shared_folder,
            resources,
            logins,
            protected,
        })
    }

    /// Read-only files that need a copy (see [`pinned_copy`]): all of them for Apple's, and git
    /// pointers whose path is spelled differently inside.
    pub(super) fn volume_arg(
        &self,
        container: &str,
        index: usize,
        mount: &Mount,
    ) -> Result<String> {
        if !mount.read_only || !mount.path.is_file() {
            return Ok(mount.volume_arg());
        }
        match mapped_pointer(mount) {
            Some(text) => pinned_copy(container, index, mount, Some(text)),
            None if self.engine == Engine::Apple => pinned_copy(container, index, mount, None),
            None => Ok(mount.volume_arg()),
        }
    }

    pub(super) fn clear_pins(&self, container: &str) {
        std::fs::remove_dir_all(pin_dir(container)).ok();
    }
}
