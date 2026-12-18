use super::*;

/// A throwaway container of worki's image with a Claude Code account's folder mounted as its
/// config folder: to sign the account in and check it. It needs Linux, since Claude Code on macOS
/// keeps its login in the Keychain instead of the folder. Removed when dropped, as a program run
/// with a terminal (`-t`) keeps its container going after the engine's CLI was killed.
pub struct AccountRun {
    pub launch: Launch,
    pub(super) container: Option<(Container, String)>,
}

/// The file Claude Code keeps its login in, in a login folder.
pub const LOGIN_FILE: &str = ".credentials.json";

/// Where an account keeps its login: a folder of its own inside the account's, so environments
/// can share the login without anything else of the account. Moves a login from where older
/// versions kept it, the account's folder itself.
pub fn account_login_dir(account_dir: &Path) -> Result<PathBuf> {
    let dir = account_dir.join("login");
    std::fs::create_dir_all(&dir)?;
    let (old, new) = (account_dir.join(LOGIN_FILE), dir.join(LOGIN_FILE));
    if old.exists() && !new.exists() {
        std::fs::rename(&old, &new)?;
    }
    Ok(dir)
}

/// Runs `command` with `config` as Claude Code's config folder and, when given, `login` as where
/// it keeps its login, in a throwaway container with Docker, else Podman, else Apple's, else in a
/// throwaway sandbox with sbx.
pub fn account_launch(
    config: &Path,
    login: Option<&Path>,
    command: &str,
    interactive: bool,
) -> Result<AccountRun> {
    let mounts = writable_mounts([
        (Some(config), crate::CLAUDE_CONFIG_ENV),
        (login, crate::CLAUDE_LOGIN_ENV),
    ])?;
    sign_in_launch("claude", &mounts, None, command, interactive)
}

/// Runs `command` for signing an agent of [`crate::BUILT_IN_AGENTS`] in, after `install`, in a
/// throwaway container like [`account_launch`]'s, with `staged` as its home: the agent's login
/// file ends up where the agent keeps it in it.
pub fn agent_login_launch(
    login: &crate::BuiltInAgent,
    staged: &Path,
    install: &str,
    command: &str,
) -> Result<AccountRun> {
    let mounts = writable_mounts([(Some(staged), login.env)])?;
    let file_login = login
        .file_login_env()
        .map(|(var, value)| format!("{var}={value} "))
        .unwrap_or_default();
    let command = format!("HOME=\"${}\" {file_login}{command}", login.env);
    sign_in_launch(login.executable, &mounts, Some(install), &command, true)
}

/// Runs `command` on this computer with each of `mounts` in its variable. Off the Mac, agents
/// keep their login in a file anyway, so a sign-in needs no container to end up as one. The
/// agent must already be installed: its installer would change the user's own home.
pub(super) fn host_account_launch(
    executable: &str,
    mut env: Vec<(String, String)>,
    command: &str,
) -> Result<AccountRun> {
    let found = host_which(executable)
        .with_context(|| format!("Install {executable} on this computer to sign in with it."))?;
    let dir = Path::new(&found).parent().unwrap_or(Path::new("/"));
    let rest = std::env::var_os("PATH").unwrap_or_default();
    let path = std::env::join_paths(
        std::iter::once(dir.to_path_buf()).chain(std::env::split_paths(&rest)),
    )?;
    env.push(("PATH".into(), path.to_string_lossy().into_owned()));
    let launch = Launch {
        program: crate::os::sh(),
        args: vec!["-c".into(), command.into()],
        env,
        clear_env: false,
        cwd: std::env::temp_dir(),
    };
    Ok(AccountRun {
        launch,
        container: None,
    })
}

/// Runs a sign-in `command` of `executable` with `mounts`: on the Mac in a throwaway container
/// ([`throwaway_launch`]), elsewhere on the host ([`host_account_launch`]).
pub(super) fn sign_in_launch(
    executable: &str,
    mounts: &[(Mount, &str)],
    install: Option<&str>,
    command: &str,
    interactive: bool,
) -> Result<AccountRun> {
    if AGENT_LOGIN_IN_FILE {
        host_account_launch(executable, mount_env(mounts), command)
    } else {
        throwaway_launch(mounts, install, command, interactive)
    }
}

/// Each mount's path in its variable.
pub(super) fn mount_env(mounts: &[(Mount, &str)]) -> Vec<(String, String)> {
    mounts
        .iter()
        .map(|(mount, var)| (var.to_string(), mount.path.display().to_string()))
        .collect()
}

/// Runs `command` in a throwaway container or sandbox with `mounts`, each also in its variable,
/// after `install`. Without it, sbx's sandboxes get Claude Code, which worki's image has.
pub(super) fn throwaway_launch(
    mounts: &[(Mount, &str)],
    install: Option<&str>,
    command: &str,
    interactive: bool,
) -> Result<AccountRun> {
    let env = mount_env(mounts);
    static RUNS: AtomicU64 = AtomicU64::new(0);
    let name = format!(
        "worki_account-{}-{}",
        std::process::id(),
        RUNS.fetch_add(1, Ordering::SeqCst)
    );
    let mut problems = Vec::new();
    let mut ready = None;
    for engine in [Engine::Docker, Engine::Podman, Engine::Apple, Engine::Sbx] {
        let image = if engine == Engine::Sbx {
            SANDBOX_KIT
        } else {
            DEFAULT_CONTAINER_IMAGE
        };
        let c = Container::new(engine, image.into());
        let problem = if c.engine.binary().is_err() {
            "not installed"
        } else if !c.engine_running() {
            "not running"
        } else if !c.image_present() {
            "worki's image isn't built yet"
        } else {
            ready = Some(c);
            break;
        };
        problems.push(format!("{}: {problem}", engine.display()));
    }
    let Some(engine) = ready else {
        bail!(
            "worki signs accounts in inside a container, so the login ends up as a file it can \
             share rather than in this Mac's Keychain, and none is ready ({}). Open Isolation \
             and use Set up on one of them.",
            problems.join("; ")
        );
    };
    let install = match (install, engine.engine) {
        (Some(install), _) => Some(install),
        (None, Engine::Sbx) => Some(CLAUDE_INSTALLER),
        (None, _) => None,
    };
    let command = match install {
        Some(install) => {
            format!("export PATH=\"$HOME/.local/bin:$PATH\"; ( {install}\n) >&2 && {command}")
        }
        None => command.to_owned(),
    };
    let command = command.as_str();
    let tty = if interactive { "-it" } else { "-i" };
    let args = match engine.engine {
        Engine::Sbx => {
            engine.create_for_account(&name, mounts)?;
            ["exec", tty, &name, "bash", "-lc", command]
                .map(String::from)
                .into()
        }
        _ => {
            let mut args: Vec<String> = ["run", "--rm", tty, "--name", &name]
                .map(String::from)
                .into();
            args.extend(engine.engine.mount_options().iter().map(|o| o.to_string()));
            for (mount, var) in mounts {
                args.extend([
                    "-v".into(),
                    mount.volume_arg(),
                    "-e".into(),
                    var.to_string(),
                ]);
            }
            args.extend([engine.image.as_str(), "bash", "-lc", command].map(String::from));
            args
        }
    };
    let launch = Launch {
        program: engine.engine.binary()?.display().to_string(),
        args,
        env,
        clear_env: false,
        cwd: std::env::temp_dir(),
    };
    Ok(AccountRun {
        launch,
        container: Some((engine, name)),
    })
}
