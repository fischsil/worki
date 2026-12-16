//! Container isolation: one container (or Docker Sandboxes or Apple container microVM) per
//! worktree, run by `sbx`, `docker`, `podman` or Apple's `container`. Folders are bind-mounted at
//! the same absolute path, so git worktree pointers resolve unchanged inside; git metadata that
//! could make the human's own git run agent-written code is mounted read-only.

use crate::trace::Traced;
use std::collections::BTreeMap;
use std::ffi::OsStr;
use std::path::{Path, PathBuf};
use std::process::{Command, Output, Stdio};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};

use anyhow::{bail, Context, Result};
use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::{
    check_output, command_path, ensure_relative, ensure_valid_env, file_contents, home_path,
    host_which, pack_home_files, stderr_text, Backend, Check, Fix, Isolation, Launch,
    LaunchRequest, Outdated, ProjectKind, Resources, Template, Workspace, PROJECT_FOLDER,
    READ_FILE_SCRIPT, WRITE_FILE_SCRIPT,
};

/// sbx's kit for every sandbox: agents are installed on first use, not taken from sbx's agent
/// kits, whose proxy signs Claude Code in with sbx's own login over the account's.
pub const SANDBOX_KIT: &str = "shell";
/// Built locally by "Set up" for Docker, Podman and Apple containers.
pub const DEFAULT_CONTAINER_IMAGE: &str = "worki-agent:1";
pub const CLAUDE_INSTALLER: &str = "curl -fsSL https://claude.ai/install.sh | bash";
const AGENT_CONTAINERFILE: &str = include_str!("worki-agent.Containerfile");

/// Environments worki creates; anything else belongs to the user and is never touched.
const NAME_PREFIX: &str = "worki-";

use crate::os::{AGENT_LOGIN_IN_FILE, ENGINES_IN_VM, INSTALL_PODMAN};

const MACOS: bool = cfg!(target_os = "macos");

/// Writes a command's stdin, e.g. a tar stream.
type Feed = Box<dyn FnOnce(&mut std::process::ChildStdin) -> std::io::Result<()>>;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum Engine {
    /// Docker Sandboxes: a microVM per sandbox, agent images built in.
    Sbx,
    Docker,
    /// Containers in a Podman machine VM on macOS, rootless on the host elsewhere.
    Podman,
    /// Apple's `container`: a lightweight VM per container (Virtualization.framework).
    Apple,
}

impl Engine {
    const ALL: [Engine; 4] = [Engine::Sbx, Engine::Docker, Engine::Podman, Engine::Apple];

    fn program(self) -> &'static str {
        match self {
            Engine::Sbx => "sbx",
            Engine::Docker => "docker",
            Engine::Podman => "podman",
            Engine::Apple => "container",
        }
    }

    pub fn display(self) -> &'static str {
        match self {
            Engine::Sbx => "Docker (sbx)",
            Engine::Docker => "Docker",
            Engine::Podman => "Podman",
            Engine::Apple => "Apple containers",
        }
    }

    /// What has to be running for the engine to answer, for "… is running".
    fn service(self) -> &'static str {
        match self {
            Engine::Sbx => "The sandbox daemon",
            Engine::Docker => "Docker",
            Engine::Podman if ENGINES_IN_VM => "The Podman machine",
            Engine::Podman => "Podman",
            Engine::Apple => "The container services",
        }
    }

    fn install_hint(self) -> &'static str {
        match self {
            Engine::Sbx => "Install it from https://docs.docker.com/ai/sandboxes/",
            Engine::Docker if ENGINES_IN_VM => {
                "Install Docker Desktop: https://www.docker.com/products/docker-desktop/"
            }
            Engine::Docker => {
                "Install Docker Engine in rootless mode: \
                 https://docs.docker.com/engine/security/rootless/"
            }
            Engine::Podman => INSTALL_PODMAN,
            Engine::Apple => {
                "Install it from https://github.com/apple/container/releases \
                 (needs a Mac with Apple silicon and macOS 26)"
            }
        }
    }

    fn noun(self) -> &'static str {
        match self {
            Engine::Sbx => "sandbox",
            _ => "container",
        }
    }

    fn binary(self) -> Result<PathBuf> {
        let name = self.program();
        [
            format!("/opt/homebrew/bin/{name}"),
            format!("/usr/local/bin/{name}"),
        ]
        .into_iter()
        .map(PathBuf::from)
        .find(|p| p.is_file())
        .or_else(|| host_which(name).map(PathBuf::from))
        .with_context(|| format!("{} is not installed", self.display()))
    }

    /// Fallback home when the environment can't be asked.
    fn default_home(self) -> &'static str {
        match self {
            Engine::Sbx => "/home/agent",
            _ => "/root",
        }
    }
}

#[derive(Clone)]
pub struct Container {
    engine: Engine,
    image: String,
    /// sbx only: saved template new sandboxes start from.
    template: Option<String>,
    /// Set for an instance bound to one environment (see [`Backend::instances`]).
    bound: Option<Bound>,
}

#[derive(Debug, Clone)]
struct Bound {
    name: String,
    /// The worktree it serves, used as working directory for commands.
    workdir: PathBuf,
}

#[derive(Debug, Clone, PartialEq, Eq)]
struct Listed {
    name: String,
    running: bool,
    workdir: Option<PathBuf>,
}

impl Container {
    pub fn new(engine: Engine, image: String) -> Self {
        Self {
            engine,
            image,
            template: None,
            bound: None,
        }
    }

    pub fn with_template(mut self, template: Option<String>) -> Self {
        self.template = template;
        self
    }

    /// Removes the worktree's environments from every installed, running engine, whichever
    /// isolation created them. Returns one message per engine that failed.
    pub fn release_everywhere(ws: &Workspace) -> Vec<String> {
        Engine::ALL
            .into_iter()
            .map(|engine| Self::new(engine, String::new()))
            .filter(|c| c.engine.binary().is_ok() && c.engine_running())
            .filter_map(|c| {
                c.release(ws)
                    .err()
                    .map(|e| format!("{}: {e:#}", c.engine.display()))
            })
            .collect()
    }

    fn bound_to(&self, listed: &Listed) -> Self {
        let workdir = listed
            .workdir
            .clone()
            .unwrap_or_else(|| self.engine.default_home().into());
        Self {
            engine: self.engine,
            image: self.image.clone(),
            template: self.template.clone(),
            bound: Some(Bound {
                name: listed.name.clone(),
                workdir,
            }),
        }
    }

    fn bound(&self) -> Result<&Bound> {
        self.bound
            .as_ref()
            .with_context(|| format!("this needs a specific {}", self.engine.noun()))
    }

    fn command(&self) -> Result<Command> {
        let mut cmd = Command::new(self.engine.binary()?);
        cmd.stdin(Stdio::null());
        Ok(cmd)
    }

    fn checked(
        &self,
        args: impl IntoIterator<Item = impl AsRef<OsStr>>,
        what: &str,
    ) -> Result<String> {
        let out = check_output(self.command()?.args(args).traced().output()?, what)?;
        Ok(String::from_utf8_lossy(&out.stdout).into_owned())
    }

    /// Whether sbx has its global network policy, which it needs before creating a sandbox. Only
    /// sbx saying so counts as missing, so an unexpected answer doesn't block anything.
    fn sbx_policy_set(&self) -> bool {
        let Ok(mut cmd) = self.command() else {
            return true;
        };
        match cmd.args(["--no-input", "policy", "ls"]).traced().output() {
            Ok(out) if !out.status.success() => !policy_missing(&format!(
                "{}{}",
                String::from_utf8_lossy(&out.stdout),
                String::from_utf8_lossy(&out.stderr)
            )),
            _ => true,
        }
    }

    /// Whether the installed sbx still offers the commands and flags worki uses, and prints a
    /// sandbox list worki can read.
    fn sbx_compatibility(&self) -> Check {
        let version = self
            .checked(["version"], "asking sbx for its version")
            .ok()
            .and_then(|v| v.split_whitespace().nth(2).map(str::to_owned))
            .unwrap_or_else(|| "sbx".into());
        let mut problems = Vec::new();
        for (command, flags) in SBX_USES {
            let mut args = command.to_vec();
            args.push("--help");
            match self
                .command()
                .and_then(|mut c| Ok(c.args(&args).traced().output()?))
            {
                Ok(out) if out.status.success() => {
                    let help = String::from_utf8_lossy(&out.stdout);
                    let missing = missing_flags(&help, flags);
                    if !missing.is_empty() {
                        problems.push(format!(
                            "`sbx {}` has no {}",
                            command.join(" "),
                            missing.join(", ")
                        ));
                    }
                }
                _ => problems.push(format!("`sbx {}` is gone", command.join(" "))),
            }
        }
        if let Err(e) = self
            .checked(["ls", "--json"], "listing sandboxes")
            .and_then(|json| parse_sbx_listing(&json))
        {
            problems.push(format!("{e:#}"));
        }
        let check = Check::new(
            "compatible",
            problems.is_empty(),
            format!("worki works with {version}"),
            format!("{version} changed in ways worki doesn't handle yet"),
        );
        if problems.is_empty() {
            check
        } else {
            check.detail(format!(
                "{}. Creating or starting sandboxes may fail; look for a worki update, or go back to an earlier sbx.",
                problems.join("; ")
            ))
        }
    }

    /// Force-removes the named environments.
    fn remove_all(&self, names: &[String], what: &str) -> Result<()> {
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
    fn listed(&self, ws: &Workspace) -> Option<Listed> {
        let name = sandbox_name(ws.worktree.as_ref()?);
        self.list().ok()?.into_iter().find(|l| l.name == name)
    }

    fn list(&self) -> Result<Vec<Listed>> {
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
    fn create(&self, name: &str, worktree: &Path, mounts: &[Mount], ws: &Workspace) -> Result<()> {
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
        let created = self.checked(&args, &format!("creating the {}", self.engine.noun()));
        if created.is_err() {
            self.clear_pins(name);
        }
        match created {
            Ok(_) if self.engine == Engine::Sbx => self.start(name),
            Ok(_) => Ok(()),
            Err(e) if policy_missing(&format!("{e:#}")) => Err(no_policy()),
            // Created before but not found in the listing (e.g. the engine changed its output
            // format): use it rather than fail.
            Err(e) if already_exists(&e) => self.start(name),
            Err(e) => Err(e),
        }
    }

    /// A sandbox with Claude Code's folders of `claude` mounted and set, for signing an account in.
    fn create_for_account(&self, name: &str, claude: &[(Mount, &str)]) -> Result<()> {
        let mut args: Vec<String> = ["create", "--name", name, "--pull", "missing"]
            .map(String::from)
            .into();
        for (mount, var) in claude {
            args.extend(["--env".into(), format!("{var}={}", mount.path.display())]);
        }
        args.push(self.image.clone());
        args.extend(claude.iter().map(|(mount, _)| mount.sbx_arg()));
        match self.checked(&args, "creating the sign-in sandbox") {
            Err(e) if policy_missing(&format!("{e:#}")) => Err(no_policy()),
            created => created.map(drop),
        }
    }

    /// sbx has no `start`; its `exec` boots a stopped sandbox. Booting it here rather than in
    /// whatever runs in it first keeps the wait where the activity log says it is.
    fn start(&self, name: &str) -> Result<()> {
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
    fn ensure_running(&self, listed: &Listed, ws: Option<&Workspace>) -> Result<()> {
        if let Some((ws, worktree)) = ws.and_then(|ws| Some((ws, ws.worktree.as_deref()?))) {
            workspace_mounts(ws, worktree);
        }
        if !listed.running {
            self.start(&listed.name)?;
        }
        Ok(())
    }

    /// Runs `sh -c script` in the bound environment's home with `args` as `$1…`, optionally
    /// feeding stdin.
    fn sh(&self, script: &str, args: &[&str], stdin: Option<Feed>) -> Result<Output> {
        let bound = self.bound()?;
        let mut cmd = self.command()?;
        cmd.arg("exec");
        if stdin.is_some() {
            cmd.arg("-i");
        }
        cmd.args([
            &bound.name,
            "sh",
            "-c",
            &format!("cd \"$HOME\" && {script}"),
            "_",
        ])
        .args(args);
        cmd.stdout(Stdio::piped()).stderr(Stdio::piped());
        let Some(feed) = stdin else {
            return Ok(cmd.traced().output()?);
        };
        let mut child = cmd.stdin(Stdio::piped()).traced().spawn()?;
        let mut input = child.stdin.take().context("stdin")?;
        feed(&mut input)?;
        drop(input);
        Ok(child.wait_with_output()?)
    }

    /// `--cpus` and `-m` for creating an environment.
    fn resource_args(&self, resources: Resources) -> Vec<String> {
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
    fn made_with(&self) -> Option<MadeWith> {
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
            r#"bash -lc 'printf "\n{MARK}%s\t%s\t%s\t%s{fields}\n" "${}" "${}" "${SHARED_FOLDER_ENV}" "${RESOURCES_ENV}"{vars}'"#,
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
        })
    }

    /// Times a TLS connection to Anthropic's API from a throwaway container of the image.
    fn probe_network(&self) -> Probe {
        let script = format!(
            "command -v curl >/dev/null || exit 127; curl -sS -m {PROBE_TIMEOUT_SECS} -o /dev/null -w '%{{time_appconnect}}' https://{PROBE_HOST}"
        );
        let out = self.command().and_then(|mut c| {
            Ok(c.args([
                "run",
                "--rm",
                "--entrypoint",
                "sh",
                &self.image,
                "-c",
                &script,
            ])
            .traced()
            .output()?)
        });
        match out {
            Ok(o) if o.status.code() == Some(127) => Probe::Skipped,
            Ok(o) if o.status.success() => String::from_utf8_lossy(&o.stdout)
                .trim()
                .parse()
                .map_or(Probe::Skipped, Probe::Connected),
            Ok(o) => Probe::Failed(stderr_text(&o)),
            Err(e) => Probe::Failed(format!("{e:#}")),
        }
    }

    fn image_present(&self) -> bool {
        self.engine == Engine::Sbx
            || self.command().is_ok_and(|mut c| {
                c.args(["image", "inspect", &self.image])
                    .traced()
                    .output()
                    .is_ok_and(|o| o.status.success())
            })
    }

    /// `container system status --format json`, when the services run.
    fn apple_status(&self) -> Option<Value> {
        let out = self
            .checked(
                ["system", "status", "--format", "json"],
                "checking the services",
            )
            .ok()?;
        Some(serde_json::from_str(&out).unwrap_or(Value::Null))
    }

    /// Read-only files that need a copy (see [`pinned_copy`]): all of them for Apple's, and git
    /// pointers whose path is spelled differently inside.
    fn volume_arg(&self, container: &str, index: usize, mount: &Mount) -> Result<String> {
        if !mount.read_only || !mount.path.is_file() {
            return Ok(mount.volume_arg());
        }
        match mapped_pointer(mount) {
            Some(text) => pinned_copy(container, index, mount, Some(text)),
            None if self.engine == Engine::Apple => pinned_copy(container, index, mount, None),
            None => Ok(mount.volume_arg()),
        }
    }

    fn clear_pins(&self, container: &str) {
        std::fs::remove_dir_all(pin_dir(container)).ok();
    }

    /// Rootless Docker maps root in a container to the user who runs it.
    fn docker_rootless(&self) -> bool {
        self.checked(
            ["info", "--format", "{{json .SecurityOptions}}"],
            "docker info",
        )
        .is_ok_and(|out| out.contains("rootless"))
    }

    fn engine_running(&self) -> bool {
        let Ok(mut cmd) = self.command() else {
            return false;
        };
        match self.engine {
            Engine::Sbx => cmd
                .args(["daemon", "status"])
                .traced()
                .output()
                .is_ok_and(|o| String::from_utf8_lossy(&o.stdout).contains("running")),
            Engine::Apple => self.apple_status().is_some(),
            _ => cmd
                .arg("info")
                .stdout(Stdio::null())
                .stderr(Stdio::null())
                .traced()
                .status()
                .is_ok_and(|s| s.success()),
        }
    }
}

/// Runs `cmd`, passing stdout and stderr lines to `log` as they arrive; fails with the last lines
/// when the command does.
fn stream_lines(cmd: &mut Command, log: &mut dyn FnMut(String)) -> Result<()> {
    use std::io::BufRead;
    let mut child = cmd
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .traced()
        .spawn()?;
    let (tx, rx) = std::sync::mpsc::channel::<String>();
    let readers: Vec<_> = [
        child
            .stdout
            .take()
            .map(|s| Box::new(s) as Box<dyn std::io::Read + Send>),
        child
            .stderr
            .take()
            .map(|s| Box::new(s) as Box<dyn std::io::Read + Send>),
    ]
    .into_iter()
    .flatten()
    .map(|r| {
        let tx = tx.clone();
        std::thread::spawn(move || {
            for line in std::io::BufReader::new(r).lines().map_while(Result::ok) {
                if tx.send(line).is_err() {
                    break;
                }
            }
        })
    })
    .collect();
    drop(tx);
    let mut tail = std::collections::VecDeque::with_capacity(8);
    for line in rx {
        if tail.len() == 8 {
            tail.pop_front();
        }
        tail.push_back(line.clone());
        log(line);
    }
    for r in readers {
        r.join().ok();
    }
    let status = child.wait()?;
    if !status.success() {
        bail!("{}", tail.into_iter().collect::<Vec<_>>().join("\n"));
    }
    Ok(())
}

/// `sbx ls --json`: a list of `{name, status, workspaces:[…]}` (sbx 0.51 and later), or the same
/// list under `sandboxes` (earlier versions).
fn parse_sbx_listing(json: &str) -> Result<Vec<Listed>> {
    let value: Value = serde_json::from_str(json).context("unexpected `sbx ls --json` output")?;
    let sandboxes = match &value {
        Value::Array(list) => list,
        Value::Object(o) if o.is_empty() => return Ok(Vec::new()),
        _ => value["sandboxes"].as_array().ok_or_else(|| {
            anyhow::anyhow!("`sbx ls --json` prints a format this version of worki doesn't know")
        })?,
    };
    sandboxes
        .iter()
        .map(|s| {
            Ok(Listed {
                name: s["name"]
                    .as_str()
                    .ok_or_else(|| {
                        anyhow::anyhow!("`sbx ls --json` lists sandboxes without a name field")
                    })?
                    .to_owned(),
                running: s["status"].as_str() == Some("running"),
                workdir: s["workspaces"][0]
                    .as_str()
                    .map(|w| PathBuf::from(w.split(':').next().unwrap_or(w))),
            })
        })
        .collect()
}

/// sbx's answer when its global network policy hasn't been set up yet.
fn policy_missing(text: &str) -> bool {
    text.contains("policy has not been initialized")
}

fn no_policy() -> anyhow::Error {
    anyhow::anyhow!(
        "Docker (sbx) needs a network policy before the first sandbox: open Isolation and use \
         Set up on the network policy check, or run `sbx policy init balanced`"
    )
}

/// The engine refused to create an environment because one with that name exists: sbx says
/// "already exists", Docker and Podman "is already in use".
fn already_exists(error: &anyhow::Error) -> bool {
    let text = format!("{error:#}");
    text.contains("already exists") || text.contains("is already in use")
}

/// Lets Claude Code's Remote Control connect from Docker Sandboxes, which sbx blocks until its
/// `claude.remoteControl` setting is on. The setting covers every sandbox, so it's checked once
/// per run of worki.
pub fn allow_sbx_remote_control() -> Result<()> {
    static ALLOWED: AtomicBool = AtomicBool::new(false);
    if ALLOWED.load(Ordering::Relaxed) {
        return Ok(());
    }
    let sbx = Container::new(Engine::Sbx, SANDBOX_KIT.into());
    let current = sbx.checked(
        ["--no-input", "settings", "get", "claude.remoteControl"],
        "reading sbx's Remote Control setting",
    )?;
    if current.trim() != "true" {
        sbx.checked(
            [
                "--no-input",
                "settings",
                "set",
                "claude.remoteControl",
                "true",
            ],
            "allowing Remote Control in sbx",
        )?;
    }
    ALLOWED.store(true, Ordering::Relaxed);
    Ok(())
}

/// What worki runs sbx with, as `(subcommand, flags it passes)`. The doctor checks the
/// installed sbx still offers each, since sbx changes its command line between releases.
const SBX_USES: &[(&[&str], &[&str])] = &[
    (&["create"], &["--name", "--pull", "--template", "--env"]),
    (&["exec"], &["--interactive", "--tty", "--workdir", "--env"]),
    (&["ls"], &["--json"]),
    (&["rm"], &["--force"]),
    (&["stop"], &[]),
    (&["template", "ls"], &["--json"]),
    (&["template", "rm"], &["--force"]),
    (&["template", "save"], &[]),
    (&["policy", "ls"], &[]),
    (&["policy", "init"], &[]),
    (&["settings", "get"], &[]),
    (&["settings", "set"], &[]),
];

/// The flags of `uses` that `help` (a subcommand's `--help` output) doesn't mention.
fn missing_flags<'a>(help: &str, uses: &[&'a str]) -> Vec<&'a str> {
    uses.iter()
        .copied()
        .filter(|flag| {
            !help
                .split(|c: char| c.is_whitespace() || c == ',' || c == '=')
                .any(|word| word == *flag)
        })
        .collect()
}

/// `docker ps --format json` prints one object per line with `Names` as a string and `Labels` as
/// `k=v,k=v`; `podman ps --format json` prints an array with `Names` as a list and `Labels` as an
/// object. Both are accepted.
fn parse_ps_listing(text: &str) -> Result<Vec<Listed>> {
    let trimmed = text.trim();
    let items: Vec<Value> = if trimmed.is_empty() {
        Vec::new()
    } else if trimmed.starts_with('[') {
        serde_json::from_str(trimmed).context("unexpected `ps --format json` output")?
    } else {
        trimmed
            .lines()
            .filter(|l| !l.trim().is_empty())
            .map(serde_json::from_str)
            .collect::<Result<_, _>>()?
    };
    Ok(items
        .iter()
        .filter_map(|c| {
            let name = match &c["Names"] {
                Value::String(s) => s.split(',').next()?.to_owned(),
                Value::Array(a) => a.first()?.as_str()?.to_owned(),
                _ => return None,
            };
            let state = c["State"].as_str().unwrap_or_default().to_ascii_lowercase();
            let workdir = match &c["Labels"] {
                Value::Object(m) => m
                    .get("worki.workdir")
                    .and_then(Value::as_str)
                    .map(PathBuf::from),
                Value::String(s) => s
                    .split(',')
                    .find_map(|kv| kv.strip_prefix("worki.workdir="))
                    .map(PathBuf::from),
                _ => None,
            };
            Some(Listed {
                name,
                running: state == "running",
                workdir,
            })
        })
        .collect())
}

/// `container ls --format json`: a list of `{id, configuration: {id, labels}, status}`, where
/// `status` is `{state}` since 1.x and a plain string before.
fn parse_apple_listing(text: &str) -> Result<Vec<Listed>> {
    let trimmed = text.trim();
    if trimmed.is_empty() {
        return Ok(Vec::new());
    }
    let items: Vec<Value> =
        serde_json::from_str(trimmed).context("unexpected `container ls --format json` output")?;
    Ok(items
        .iter()
        .filter_map(|c| {
            let config = &c["configuration"];
            let name = config["id"].as_str().or(c["id"].as_str())?.to_owned();
            let state = c["status"]["state"]
                .as_str()
                .or(c["status"].as_str())
                .unwrap_or_default();
            let workdir = config["labels"]["worki.workdir"]
                .as_str()
                .map(PathBuf::from);
            Some(Listed {
                name,
                running: state.eq_ignore_ascii_case("running"),
                workdir,
            })
        })
        .collect())
}

/// `container image ls --format json`: a list of `{configuration: {name, creationDate},
/// variants: [{size}]}`. Dates are RFC 3339, or seconds since 2001 from older versions.
fn parse_apple_image_listing(text: &str) -> Vec<Template> {
    const SINCE_2001: i64 = 978_307_200;
    let Ok(items) = serde_json::from_str::<Vec<Value>>(text.trim()) else {
        return Vec::new();
    };
    items
        .iter()
        .filter_map(|i| {
            let config = &i["configuration"];
            let name = config["name"].as_str()?.to_owned();
            let created = match &config["creationDate"] {
                Value::String(s) => parse_created(s),
                Value::Number(n) => n.as_f64().map(|s| s as i64 + SINCE_2001),
                _ => None,
            };
            let size = i["variants"]
                .as_array()
                .map(|v| v.iter().filter_map(|v| v["size"].as_u64()).sum())
                .filter(|&s| s > 0);
            Some(Template {
                name,
                created,
                size,
            })
        })
        .collect()
}

/// Stable environment name for a worktree: readable part from the folder name, uniqueness from
/// a hash of the full path. Valid for every engine (letters, digits, `-`).
pub fn sandbox_name(worktree: &Path) -> String {
    let base: String = worktree
        .file_name()
        .map(|n| n.to_string_lossy().to_ascii_lowercase())
        .unwrap_or_default()
        .chars()
        .map(|c| if c.is_ascii_alphanumeric() { c } else { '-' })
        .collect();
    let base = base.trim_matches('-');
    let base: String = base.chars().take(30).collect();
    format!(
        "{NAME_PREFIX}{}-{:06x}",
        if base.is_empty() { "worktree" } else { &base },
        crate::fnv1a(Path::new(&container_path(worktree))) & 0xff_ffff
    )
}

/// Where a host path is inside a container: the same path, except on Windows, where `C:\x` is
/// `/c/x` as in Git Bash, so paths in agent output read the same there.
pub(crate) fn container_path(host: &Path) -> String {
    crate::os::shell_path(host)
}

#[derive(Debug, Clone, PartialEq, Eq)]
struct Mount {
    path: PathBuf,
    read_only: bool,
}

impl Mount {
    fn sbx_arg(&self) -> String {
        format!(
            "{}{}",
            self.path.display(),
            if self.read_only { ":ro" } else { "" }
        )
    }

    fn volume_arg(&self) -> String {
        format!(
            "{}:{}{}",
            self.path.display(),
            container_path(&self.path),
            if self.read_only { ":ro" } else { "" }
        )
    }
}

/// Where the project's shared folder is, in environments that have one.
const SHARED_FOLDER_ENV: &str = "WORKI_PROJECT_DIR";
/// The CPUs and memory worki asked for when creating the environment.
const RESOURCES_ENV: &str = "WORKI_RESOURCES";

/// `dirs`, made if missing, as writable mounts with the variable that tells each; unset ones
/// left out.
fn writable_mounts<'a>(
    dirs: impl IntoIterator<Item = (Option<&'a Path>, &'static str)>,
) -> Result<Vec<(Mount, &'static str)>> {
    let mut out = Vec::new();
    for (dir, var) in dirs {
        let Some(dir) = dir else { continue };
        std::fs::create_dir_all(dir)?;
        let mount = Mount {
            path: dir.to_owned(),
            read_only: false,
        };
        out.push((mount, var));
    }
    Ok(out)
}

/// What of a [`Workspace`] an environment is made with, and replaced when it changes.
#[derive(Debug, PartialEq, Eq)]
struct MadeWith {
    agent_dirs: BTreeMap<String, PathBuf>,
    shared_folder: bool,
    resources: Resources,
    logins: BTreeMap<String, PathBuf>,
}

impl MadeWith {
    /// In the container's spelling of paths, the one [`Container::made_with`] reads back.
    fn of(ws: &Workspace) -> Self {
        let inside = |dirs: &BTreeMap<String, PathBuf>| {
            dirs.iter()
                .map(|(agent, dir)| (agent.clone(), container_path(dir).into()))
                .collect()
        };
        Self {
            agent_dirs: inside(&ws.agent_dirs),
            shared_folder: ws.shared_folder.is_some(),
            resources: ws.resources,
            logins: inside(&ws.logins),
        }
    }
}

/// `cpus=4,memory=8`, leaving out unset ones. Environments from before this was recorded read as
/// unset, so they're only replaced once resources are set.
fn resources_mark(resources: Resources) -> String {
    let mut parts = Vec::new();
    parts.extend(resources.cpus.map(|c| format!("cpus={c}")));
    parts.extend(resources.memory_gb.map(|m| format!("memory={m}")));
    parts.join(",")
}

fn parse_resources_mark(mark: &str) -> Resources {
    let mut resources = Resources::default();
    for part in mark.split(',') {
        match part.trim().split_once('=') {
            Some(("cpus", v)) => resources.cpus = v.parse().ok(),
            Some(("memory", v)) => resources.memory_gb = v.parse().ok(),
            _ => {}
        }
    }
    resources
}

/// A plain folder has no git data to protect: it is mounted writable as it is, and nothing is
/// created in it.
fn workspace_mounts(ws: &Workspace, worktree: &Path) -> Vec<Mount> {
    match ws.kind {
        ProjectKind::Folder => vec![Mount {
            path: worktree.to_path_buf(),
            read_only: false,
        }],
        ProjectKind::Git => mounts(&ws.repo, worktree, admin_dir(worktree).as_deref()),
    }
}

/// The worktree writable, and of the repository's `.git` only what committing and fetching
/// write: objects, refs, reflogs and the worktree's own admin folder (HEAD, index, FETCH_HEAD).
/// Everything else in `.git` is read-only, above all config files (including
/// submodules' and other worktrees') that your own git would run commands from.
fn mounts(repo: &Path, worktree: &Path, admin_dir: Option<&Path>) -> Vec<Mount> {
    let git = repo.join(".git");
    let mount = |path: PathBuf, read_only| Mount { path, read_only };
    if crate::same_dir(worktree, repo) {
        return main_checkout_mounts(repo);
    }
    let mut writable = vec![git.join("objects"), git.join("refs"), git.join("logs")];
    writable.extend(admin_dir.map(Path::to_path_buf));
    for dir in &writable {
        std::fs::create_dir_all(dir).ok();
    }
    let mut pinned = vec![worktree.join(".git")];
    if let Some(admin) = admin_dir {
        pinned.extend([admin.join("gitdir"), admin.join("commondir")]);
    }
    [mount(worktree.to_path_buf(), false), mount(git, true)]
        .into_iter()
        .chain(writable.into_iter().map(|p| mount(p, false)))
        .chain(pinned.into_iter().map(|p| mount(p, true)))
        .filter(|m| m.path.exists())
        .collect()
}

/// In the main checkout git writes HEAD and the index into `.git` itself, so `.git` stays
/// writable; what your own git runs commands from is read-only on top of it: hooks, config, and
/// the folders holding submodules' and other worktrees' config. The folders are created first,
/// since an agent could otherwise create one itself, hooks included.
fn main_checkout_mounts(repo: &Path) -> Vec<Mount> {
    let git = repo.join(".git");
    let protected = ["hooks", "info", "modules", "worktrees"].map(|d| git.join(d));
    for dir in &protected {
        std::fs::create_dir_all(dir).ok();
    }
    [Mount {
        path: repo.to_path_buf(),
        read_only: false,
    }]
    .into_iter()
    .chain(
        protected
            .into_iter()
            .chain([git.join("config")])
            .filter(|p| p.exists())
            .map(|path| Mount {
                path,
                read_only: true,
            }),
    )
    .collect()
}

/// Images sbx keeps for itself in its template list: kits assembled onto a base or snapshot (a
/// cache), and Docker's base images.
fn sbx_internal(tag: &str) -> bool {
    ["sandbox-kit-assembled:", "docker/sandbox-templates:"]
        .iter()
        .any(|repo| tag.starts_with(repo))
}

/// `docker.io/library/app:1` and `localhost/app:1` are the same image as `app:1`.
fn short_image_name(tag: &str) -> String {
    let tag = tag.strip_prefix("docker.io/").unwrap_or(tag);
    let tag = tag.strip_prefix("library/").unwrap_or(tag);
    let tag = tag.strip_prefix("localhost/").unwrap_or(tag);
    if tag.contains(':') || tag.contains('@') {
        tag.to_owned()
    } else {
        format!("{tag}:latest")
    }
}

/// Tags from `sbx template ls --json`, with when they were created (Unix seconds) when listed:
/// a list (or `{"templates"|"images": [...]}`) of entries with `repository` and `tag`, a `tags`
/// list, or a single `tag`/`name`/`reference`.
fn parse_template_listing(json: &str) -> Vec<Template> {
    let Ok(value) = serde_json::from_str::<serde_json::Value>(json) else {
        return Vec::new();
    };
    let entries = match &value {
        serde_json::Value::Array(a) => a.clone(),
        serde_json::Value::Object(o) => ["templates", "images", "items"]
            .iter()
            .find_map(|k| o.get(*k).and_then(|v| v.as_array()).cloned())
            .unwrap_or_default(),
        _ => Vec::new(),
    };
    let value = |e: &serde_json::Value, keys: &[&str]| {
        e.as_object().and_then(|o| {
            o.iter()
                .find(|(k, _)| keys.iter().any(|w| k.eq_ignore_ascii_case(w)))
                .map(|(_, v)| v.clone())
        })
    };
    let field = |e: &serde_json::Value, keys: &[&str]| {
        value(e, keys).and_then(|v| v.as_str().map(str::to_owned))
    };
    let mut tags = Vec::new();
    for e in &entries {
        let created = value(e, &["created", "createdAt", "created_at"]).and_then(|v| match v {
            serde_json::Value::Number(n) => n.as_i64(),
            serde_json::Value::String(s) => parse_created(&s),
            _ => None,
        });
        let size = value(e, &["size"]).and_then(|v| match v {
            serde_json::Value::Number(n) => n.as_u64(),
            serde_json::Value::String(s) => parse_size(&s),
            _ => None,
        });
        let template = |name: String| Template {
            name,
            created,
            size,
        };
        if let Some(list) = value(e, &["tags"]).and_then(|v| v.as_array().cloned()) {
            tags.extend(
                list.iter()
                    .filter_map(|t| t.as_str())
                    .map(|t| template(t.to_owned())),
            );
        } else if let (Some(repo), Some(tag)) =
            (field(e, &["repository", "repo"]), field(e, &["tag"]))
        {
            tags.push(template(format!("{repo}:{tag}")));
        } else if let Some(tag) = field(e, &["tag", "name", "reference", "ref"]) {
            tags.push(template(tag));
        } else if let Some(tag) = e.as_str() {
            tags.push(template(tag.to_owned()));
        }
    }
    tags.retain(|t| !t.name.is_empty() && !t.name.contains("<none>"));
    tags
}

/// Bytes from the sizes Docker and Podman print: `590MB`, `4.02GB`, `1.1 kB` (powers of 1000).
fn parse_size(text: &str) -> Option<u64> {
    let text = text.trim();
    let split = text.find(|c: char| !(c.is_ascii_digit() || c == '.'))?;
    let (number, unit) = text.split_at(split);
    let number: f64 = number.parse().ok()?;
    let factor = match unit.trim().to_ascii_uppercase().as_str() {
        "B" => 1e0,
        "KB" => 1e3,
        "MB" => 1e6,
        "GB" => 1e9,
        "TB" => 1e12,
        _ => return None,
    };
    Some((number * factor).round() as u64)
}

/// Unix seconds from the dates engines print: `2026-11-04 10:12:00 +0100 CET` (Docker,
/// Podman), `2026-11-04T10:12:00.5Z` or `…+01:00` (RFC 3339).
fn parse_created(text: &str) -> Option<i64> {
    let text = text.trim();
    let num = |s: &str| s.parse::<i64>().ok();
    let (date, rest) = text.split_at_checked(10)?;
    let mut ymd = date.split('-').map(num);
    let (y, m, d) = (ymd.next()??, ymd.next()??, ymd.next()??);
    let rest = rest.strip_prefix([' ', 'T'])?;
    let (time, zone) = rest.split_at_checked(8)?;
    let mut hms = time.split(':').map(num);
    let (h, min, sec) = (hms.next()??, hms.next()??, hms.next()??);
    let zone = zone
        .trim_start_matches(|c: char| c == '.' || c.is_ascii_digit())
        .trim_start();
    let offset = if zone.starts_with('Z') || zone.is_empty() {
        0
    } else {
        let sign = if zone.starts_with('-') { -1 } else { 1 };
        let digits: String = zone[1..]
            .chars()
            .take_while(|c| c.is_ascii_digit() || *c == ':')
            .filter(char::is_ascii_digit)
            .collect();
        if digits.len() != 4 {
            return None;
        }
        sign * (num(&digits[..2])? * 3600 + num(&digits[2..])? * 60)
    };
    // Days from 1970-01-01 to the civil date (Howard Hinnant's algorithm).
    let y = if m <= 2 { y - 1 } else { y };
    let era = y.div_euclid(400);
    let yoe = y - era * 400;
    let doy = (153 * ((m + 9) % 12) + 2) / 5 + d - 1;
    let doe = yoe * 365 + yoe / 4 - yoe / 100 + doy;
    let days = era * 146_097 + doe - 719_468;
    Some(days * 86_400 + h * 3600 + min * 60 + sec - offset)
}

fn pin_dir(container: &str) -> PathBuf {
    crate::data_dir().join("pins").join(container)
}

/// Apple's services run without a kernel, but no container can boot until one is set: a
/// `default.kernel-<arch>` link in the app root's `kernels` folder. A status without the app
/// root counts as installed, so an unexpected answer doesn't block anything.
fn apple_kernel_installed(status: &Value) -> bool {
    let Some(root) = status["paths"]["appRoot"].as_str() else {
        return true;
    };
    Path::new(root)
        .join("kernels")
        .join(format!("default.kernel-{}", apple_arch()))
        .exists()
}

/// A read-only file mounted from a copy in a folder of worki's own. Apple's `container` shares a
/// file by sharing its whole folder, and that share replaces a writable mount of the same folder
/// (the worktree, or its admin folder under `.git`). A git pointer holding a path spelled
/// differently inside gets that spelling in its copy.
fn pinned_copy(
    container: &str,
    index: usize,
    mount: &Mount,
    rewritten: Option<String>,
) -> Result<String> {
    let dir = pin_dir(container);
    std::fs::create_dir_all(&dir)?;
    let file_name = mount
        .path
        .file_name()
        .map(|n| n.to_string_lossy().into_owned())
        .unwrap_or_default();
    let copy = dir.join(format!("{index}-{file_name}"));
    let copied = match rewritten {
        Some(text) => std::fs::write(&copy, text),
        None => std::fs::copy(&mount.path, &copy).map(drop),
    };
    copied.with_context(|| format!("copying {} for the container", mount.path.display()))?;
    Ok(format!(
        "{}:{}:ro",
        copy.display(),
        container_path(&mount.path)
    ))
}

/// A git pointer's text with its path as the container sees it, when that differs: a worktree's
/// `.git` file holds `gitdir: <path>`, its admin folder's `gitdir` the bare path.
fn mapped_pointer(mount: &Mount) -> Option<String> {
    let name = mount.path.file_name()?;
    if name != ".git" && name != "gitdir" {
        return None;
    }
    let text = std::fs::read_to_string(&mount.path).ok()?;
    let line = text.trim_end();
    let (prefix, path) = match crate::gitfile_target(line) {
        Some(path) => ("gitdir: ", path),
        None => ("", line),
    };
    let mapped = format!("{prefix}{}", container_path(Path::new(path)));
    (mapped != line).then(|| mapped + "\n")
}

fn apple_arch() -> &'static str {
    if cfg!(target_arch = "x86_64") {
        "amd64"
    } else {
        "arm64"
    }
}

/// Each Apple container is a VM with 1 GB by default, too little for agents running builds.
const APPLE_MEMORY_GB: u32 = 4;

const PROBE_HOST: &str = "api.anthropic.com";
const PROBE_TIMEOUT_SECS: u32 = 12;
/// Claude Code gives up on a connection after 10 seconds and makes several in a row.
const SLOW_SECS: f64 = 2.0;

#[derive(Debug, PartialEq)]
enum Probe {
    Connected(f64),
    Failed(String),
    /// The image has no curl to measure with.
    Skipped,
}

fn network_check(engine: Engine, probe: Probe) -> Option<Check> {
    let check = match probe {
        Probe::Skipped => return None,
        Probe::Connected(secs) if secs < SLOW_SECS => Check::new(
            "network",
            true,
            format!("Containers reach {PROBE_HOST} quickly"),
            "",
        )
        .detail(format!("Secure connection in {secs:.2} s")),
        Probe::Connected(secs) => Check::new(
            "network",
            false,
            "",
            format!("Connections from containers are slow ({secs:.1} s to {PROBE_HOST})"),
        )
        .detail(match engine {
            Engine::Docker if MACOS => "Agents time out like this. Docker Desktop is probably waiting on your Mac's automatic proxy discovery: in Docker Desktop → Settings → Resources → Proxies, turn on Manual proxy configuration and leave the fields empty.".to_string(),
            _ => format!("Agents time out like this. Check the {} network and proxy settings.", engine.display()),
        }),
        Probe::Failed(error) => Check::new(
            "network",
            false,
            "",
            format!("Containers can't reach {PROBE_HOST}"),
        )
        .detail(error),
    };
    Some(check)
}

fn admin_dir(worktree: &Path) -> Option<PathBuf> {
    let gitfile = std::fs::read_to_string(worktree.join(".git")).ok()?;
    Some(worktree.join(crate::gitfile_target(&gitfile)?))
}

/// A throwaway container of worki's image with a Claude Code account's folder mounted as its
/// config folder: to sign the account in and check it. It needs Linux, since Claude Code on macOS
/// keeps its login in the Keychain instead of the folder. Removed when dropped, as a program run
/// with a terminal (`-t`) keeps its container going after the engine's CLI was killed.
pub struct AccountRun {
    pub launch: Launch,
    container: Option<(Container, String)>,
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
fn host_account_launch(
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
fn sign_in_launch(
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
fn mount_env(mounts: &[(Mount, &str)]) -> Vec<(String, String)> {
    mounts
        .iter()
        .map(|(mount, var)| (var.to_string(), mount.path.display().to_string()))
        .collect()
}

/// Runs `command` in a throwaway container or sandbox with `mounts`, each also in its variable,
/// after `install`. Without it, sbx's sandboxes get Claude Code, which worki's image has.
fn throwaway_launch(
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

impl Drop for AccountRun {
    fn drop(&mut self) {
        if let Some((engine, name)) = &self.container {
            engine
                .remove_all(std::slice::from_ref(name), "removing the account container")
                .ok();
        }
    }
}

const START_DOCKER: &str = if ENGINES_IN_VM {
    "Start Docker Desktop"
} else {
    "Start Docker (`systemctl --user start docker` when rootless)"
};

/// `exec` arguments (the same for sbx, docker and podman). Values of `env` stay in the CLI's own
/// environment (`-e KEY`), so they never show up in `ps`.
fn exec_args(name: &str, req: &LaunchRequest) -> Vec<String> {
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
        let args: Vec<&str> = match self.engine {
            Engine::Sbx => vec!["template", "save", &name, tag],
            _ => vec!["commit", &name, tag],
        };
        self.checked(
            &args,
            &format!("saving a snapshot of the {} as {tag}", self.engine.noun()),
        )?;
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
        let args: &[&str] = match self.engine {
            Engine::Sbx => &["template", "rm", "--force", tag],
            _ => &["image", "rm", tag],
        };
        self.checked(args, &format!("removing the snapshot {tag}"))?;
        Ok(())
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
        if self.engine.binary().is_err() || !self.engine_running() {
            return Ok(());
        }
        let running: Vec<String> = self
            .list()?
            .into_iter()
            .filter(|s| s.running)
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
        let mut checks = Vec::new();
        let engine = self.engine.display();
        let binary = self.engine.binary();
        checks.push(
            Check::new(
                "engine",
                binary.is_ok(),
                format!("{engine} is installed"),
                format!("{engine} is not installed"),
            )
            .detail(match &binary {
                Ok(path) => path.display().to_string(),
                Err(_) => self.engine.install_hint().into(),
            }),
        );
        if binary.is_err() {
            return checks;
        }
        let apple_status = (self.engine == Engine::Apple)
            .then(|| self.apple_status())
            .flatten();
        let running = match self.engine {
            Engine::Apple => apple_status.is_some(),
            _ => self.engine_running(),
        };
        let what = self.engine.service();
        let mut check = Check::new(
            "running",
            running,
            format!("{what} is running"),
            format!("{what} is not running"),
        );
        if self.engine == Engine::Docker && !running {
            check = check.detail(format!("{}.", START_DOCKER));
        } else {
            check = check.fix_if_failed(Fix::Provision);
        }
        checks.push(check);
        if !running {
            return checks;
        }
        if self.engine == Engine::Docker && !ENGINES_IN_VM {
            checks.push(
                Check::new(
                    "rootless",
                    self.docker_rootless(),
                    "Docker runs rootless",
                    "Docker runs as root",
                )
                .detail(
                    "Agents run as root in their containers. With Docker running as root, the files \
                     they write in your worktrees belong to root. Use Docker in rootless mode \
                     (https://docs.docker.com/engine/security/rootless/) or Podman.",
                ),
            );
        }
        if self.engine == Engine::Sbx {
            checks.push(
                Check::new(
                    "policy",
                    self.sbx_policy_set(),
                    "A network policy is set up for sandboxes",
                    "No network policy is set up for sandboxes",
                )
                .detail(
                    "sbx needs one before the first sandbox. Set up applies sbx's recommended balanced policy \
                     (AI services and package registries). For another, run `sbx policy init allow-all` or \
                     `sbx policy init deny-all` in a terminal.",
                )
                .fix_if_failed(Fix::Provision),
            );
            checks.push(self.sbx_compatibility());
        }
        if let Some(status) = &apple_status {
            checks.push(
                Check::new(
                    "kernel",
                    apple_kernel_installed(status),
                    "A Linux kernel is installed for containers",
                    "No Linux kernel is installed for containers",
                )
                .detail(
                    "Containers can't start without one. Set up installs Apple's recommended kernel, \
                     like `container system kernel set --recommended`.",
                )
                .fix_if_failed(Fix::Provision),
            );
        }
        if self.engine != Engine::Sbx {
            let present = self.image_present();
            let mut check = Check::new(
                "image",
                present,
                format!("Image {} is available", self.image),
                format!("Image {} is not available", self.image),
            );
            if self.image == DEFAULT_CONTAINER_IMAGE {
                check = check
                    .detail("worki's agent image: Alpine with git, gh, ripgrep and Claude Code. Building takes a minute or two.")
                    .fix_if_failed(Fix::BuildImage);
            } else if !present {
                let pull = match self.engine {
                    Engine::Apple => "image pull",
                    _ => "pull",
                };
                check = check.detail(format!(
                    "Pull it with `{} {pull} {}`.",
                    self.engine.program(),
                    self.image
                ));
            }
            checks.push(check);
            if present {
                checks.extend(network_check(self.engine, self.probe_network()));
            }
        }
        let count = self.list().map(|l| l.len()).unwrap_or(0);
        checks.push(
            Check::new(
                "environments",
                true,
                format!("{count} worki {}(s)", self.engine.noun()),
                "",
            )
            .detail(format!(
                "One per worktree, created from `{}` on first use.",
                self.image
            )),
        );
        checks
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn host_sign_in_keeps_the_login_in_its_folder() {
        if !AGENT_LOGIN_IN_FILE {
            return;
        }
        let dir = tempfile::tempdir().unwrap();
        let (config, login) = (dir.path().join("config"), dir.path().join("login"));
        let run = sign_in_launch(
            "sh",
            &writable_mounts([
                (Some(config.as_path()), crate::CLAUDE_CONFIG_ENV),
                (Some(login.as_path()), crate::CLAUDE_LOGIN_ENV),
            ])
            .unwrap(),
            None,
            r#"echo config > "$CLAUDE_CONFIG_DIR/.claude.json" && echo login > "$CLAUDE_SECURESTORAGE_CONFIG_DIR/.credentials.json""#,
            false,
        )
        .unwrap();
        assert!(run.container.is_none());
        let status = Command::new(&run.launch.program)
            .args(&run.launch.args)
            .envs(run.launch.env.iter().map(|(k, v)| (k, v)))
            .status()
            .unwrap();
        assert!(status.success());
        assert_eq!(
            std::fs::read_to_string(config.join(".claude.json")).unwrap(),
            "config\n"
        );
        assert_eq!(
            std::fs::read_to_string(login.join(LOGIN_FILE)).unwrap(),
            "login\n"
        );
    }

    #[test]
    fn environments_are_replaced_when_what_they_were_made_with_changes() {
        let ws = Workspace {
            repo: "/r".into(),
            kind: ProjectKind::Git,
            worktree_root: "/w".into(),
            worktree: Some("/w/a".into()),
            agent_dirs: [
                ("claude".to_owned(), "/own".into()),
                ("codex".to_owned(), "/own-codex".into()),
            ]
            .into(),
            logins: [
                ("claude".to_owned(), "/acct".into()),
                ("codex".to_owned(), "/codex".into()),
            ]
            .into(),
            shared_folder: Some("/shared".into()),
            resources: Resources::default(),
            outdated: Outdated::Replace,
        };
        let made = MadeWith::of(&ws);
        assert_eq!(made, MadeWith::of(&ws.clone()));
        for changed in [
            Workspace {
                shared_folder: None,
                ..ws.clone()
            },
            Workspace {
                agent_dirs: [
                    ("claude".to_owned(), "/own".into()),
                    ("codex".to_owned(), "/own-codex-wt".into()),
                ]
                .into(),
                ..ws.clone()
            },
            Workspace {
                logins: [
                    ("claude".to_owned(), "/other".into()),
                    ("codex".to_owned(), "/codex".into()),
                ]
                .into(),
                ..ws.clone()
            },
            Workspace {
                logins: [
                    ("claude".to_owned(), "/acct".into()),
                    ("codex".to_owned(), "/codex-other".into()),
                ]
                .into(),
                ..ws.clone()
            },
            Workspace {
                logins: BTreeMap::new(),
                ..ws.clone()
            },
            Workspace {
                resources: Resources {
                    cpus: None,
                    memory_gb: Some(8),
                },
                ..ws.clone()
            },
        ] {
            assert_ne!(made, MadeWith::of(&changed));
        }
    }

    #[test]
    fn resources_survive_the_mark_and_old_environments_read_as_unset() {
        for resources in [
            Resources::default(),
            Resources {
                cpus: Some(6),
                memory_gb: None,
            },
            Resources {
                cpus: Some(2),
                memory_gb: Some(16),
            },
        ] {
            assert_eq!(parse_resources_mark(&resources_mark(resources)), resources);
        }
        assert_eq!(parse_resources_mark(""), Resources::default());
    }

    #[test]
    fn resource_args_per_engine() {
        let set = Resources {
            cpus: Some(6),
            memory_gb: Some(8),
        };
        let docker = Container::new(Engine::Docker, "i".into());
        assert_eq!(docker.resource_args(set), ["--cpus", "6", "-m", "8g"]);
        assert!(docker.resource_args(Resources::default()).is_empty());
        let apple = Container::new(Engine::Apple, "i".into());
        assert_eq!(apple.resource_args(Resources::default()), ["-m", "4g"]);
    }

    #[test]
    fn names_are_stable_valid_and_distinct() {
        let a = sandbox_name(Path::new("/Users/me/worki/worktrees/app/feature-login"));
        let b = sandbox_name(Path::new("/Users/me/worki/worktrees/api/feature-login"));
        assert_eq!(
            a,
            sandbox_name(Path::new("/Users/me/worki/worktrees/app/feature-login"))
        );
        assert_ne!(a, b);
        assert!(a.starts_with("worki-feature-login-"));
        assert!(a.chars().all(|c| c.is_ascii_alphanumeric() || c == '-'));
        assert!(sandbox_name(Path::new("/x/Agent Login_v2!")).starts_with("worki-agent-login-v2-"));
    }

    #[test]
    fn mounts_keep_git_metadata_read_only() {
        let root = tempfile::tempdir().unwrap();
        let repo = root.path().join("repo");
        let wt = root.path().join("wt");
        let admin = repo.join(".git/worktrees/wt");
        std::fs::create_dir_all(repo.join(".git/hooks")).unwrap();
        std::fs::create_dir_all(&admin).unwrap();
        std::fs::create_dir_all(&wt).unwrap();
        for f in [
            repo.join(".git/config"),
            wt.join(".git"),
            admin.join("gitdir"),
            admin.join("commondir"),
        ] {
            std::fs::write(f, "x").unwrap();
        }
        let m = mounts(&repo, &wt, Some(&admin));
        assert_eq!(
            m[0],
            Mount {
                path: wt.clone(),
                read_only: false
            }
        );
        assert_eq!(
            m[1],
            Mount {
                path: repo.join(".git"),
                read_only: true
            }
        );
        for rw in [
            repo.join(".git/objects"),
            repo.join(".git/refs"),
            repo.join(".git/logs"),
            admin.clone(),
        ] {
            let at = m.iter().position(|x| x.path == rw);
            assert!(
                at.is_some_and(|i| !m[i].read_only && i > 1),
                "{rw:?} not writable after .git in {m:?}"
            );
        }
        let admin_at = m.iter().position(|x| x.path == admin).unwrap();
        for ro in [
            wt.join(".git"),
            admin.join("gitdir"),
            admin.join("commondir"),
        ] {
            let at = m.iter().position(|x| x.path == ro);
            assert!(
                at.is_some_and(|i| m[i].read_only && i > admin_at),
                "{ro:?} not read-only over the admin folder in {m:?}"
            );
        }
        let hooks = Mount {
            path: repo.join(".git/hooks"),
            read_only: true,
        };
        assert_eq!(
            hooks.sbx_arg(),
            format!("{}:ro", repo.join(".git/hooks").display())
        );
        assert_eq!(
            hooks.volume_arg(),
            format!(
                "{}:{}:ro",
                hooks.path.display(),
                container_path(&hooks.path)
            )
        );
    }

    #[test]
    fn pointers_keep_paths_the_container_already_reads() {
        let dir = tempfile::tempdir().unwrap();
        let pointer = |name: &str, text: &str| {
            let path = dir.path().join(name);
            std::fs::write(&path, text).unwrap();
            mapped_pointer(&Mount {
                path,
                read_only: true,
            })
        };
        assert_eq!(pointer(".git", "gitdir: /r/.git/worktrees/wt\n"), None);
        assert_eq!(pointer("gitdir", "../../../../wt/.git\n"), None);
    }

    #[cfg(windows)]
    #[test]
    fn windows_paths_are_mapped_into_containers() {
        let host = Path::new(r"C:\Users\me\wt");
        assert_eq!(container_path(host), "/c/Users/me/wt");
        let mount = Mount {
            path: host.into(),
            read_only: false,
        };
        assert_eq!(mount.volume_arg(), r"C:\Users\me\wt:/c/Users/me/wt");
        assert_eq!(
            sandbox_name(host),
            sandbox_name(Path::new("C:/Users/me/wt"))
        );

        let dir = tempfile::tempdir().unwrap();
        let gitfile = dir.path().join(".git");
        std::fs::write(&gitfile, "gitdir: C:/Users/me/repo/.git/worktrees/wt\n").unwrap();
        let pointer = Mount {
            path: gitfile,
            read_only: true,
        };
        assert_eq!(
            mapped_pointer(&pointer).as_deref(),
            Some("gitdir: /c/Users/me/repo/.git/worktrees/wt\n")
        );

        let ws = Workspace {
            repo: r"C:\r".into(),
            kind: ProjectKind::Git,
            worktree_root: r"C:\w".into(),
            worktree: Some(host.into()),
            agent_dirs: [("claude".to_owned(), r"C:\worki\claude".into())].into(),
            logins: BTreeMap::new(),
            shared_folder: None,
            resources: Resources::default(),
            outdated: Outdated::Replace,
        };
        assert_eq!(
            MadeWith::of(&ws).agent_dirs["claude"],
            PathBuf::from("/c/worki/claude")
        );
    }

    #[test]
    fn a_plain_folder_is_mounted_as_it_is() {
        let root = tempfile::tempdir().unwrap();
        let folder = root.path().join("notes");
        std::fs::create_dir_all(&folder).unwrap();
        let ws = Workspace {
            repo: folder.clone(),
            kind: ProjectKind::Folder,
            worktree_root: folder.clone(),
            worktree: Some(folder.clone()),
            agent_dirs: Default::default(),
            logins: Default::default(),
            shared_folder: None,
            resources: Default::default(),
            outdated: Outdated::Keep,
        };
        assert_eq!(
            workspace_mounts(&ws, &folder),
            [Mount {
                path: folder.clone(),
                read_only: false
            }]
        );
        assert!(!folder.join(".git").exists());
    }

    #[test]
    fn main_checkout_mounts_protect_what_git_runs_from() {
        let root = tempfile::tempdir().unwrap();
        let repo = root.path().join("repo");
        std::fs::create_dir_all(repo.join(".git")).unwrap();
        std::fs::write(repo.join(".git/config"), "x").unwrap();

        let m = mounts(&repo, &repo, None);
        assert_eq!(
            m[0],
            Mount {
                path: repo.clone(),
                read_only: false
            }
        );
        for ro in ["hooks", "config", "info", "modules", "worktrees"] {
            let path = repo.join(".git").join(ro);
            assert!(path.exists(), "{ro} is created so it can be mounted");
            assert!(
                m.contains(&Mount {
                    path,
                    read_only: true
                }),
                "{ro} not read-only in {m:?}"
            );
        }
    }

    #[test]
    fn hides_what_sbx_keeps_for_itself() {
        let listed = [
            "docker.io/library/sandbox-kit-assembled:5e1f2145",
            "docker.io/docker/sandbox-templates:shell-docker",
        ];
        assert!(listed.iter().all(|t| sbx_internal(&short_image_name(t))));
        assert!(!sbx_internal("worki-selfy-claude:20261114-2039"));
    }

    #[test]
    fn shortens_image_names() {
        assert_eq!(
            short_image_name("docker.io/library/worki-sam:1"),
            "worki-sam:1"
        );
        assert_eq!(short_image_name("localhost/worki-sam:1"), "worki-sam:1");
        assert_eq!(short_image_name("ghcr.io/me/app:2"), "ghcr.io/me/app:2");
        assert_eq!(short_image_name("app"), "app:latest");
    }

    fn template(name: &str, created: Option<i64>, size: Option<u64>) -> Template {
        Template {
            name: name.into(),
            created,
            size,
        }
    }

    #[test]
    fn reads_image_sizes() {
        assert_eq!(parse_size("590MB"), Some(590_000_000));
        assert_eq!(parse_size("4.02GB"), Some(4_020_000_000));
        assert_eq!(parse_size("1.1 kB"), Some(1_100));
        assert_eq!(parse_size("12B"), Some(12));
        assert_eq!(parse_size("big"), None);
    }

    #[test]
    fn reads_template_listings() {
        assert_eq!(
            parse_template_listing(
                r#"[{"Repository":"worki-app","Tag":"1","CreatedAt":"2026-11-04T09:12:00Z"},{"tags":["a:1","b:2"]}]"#
            ),
            [
                template("worki-app:1", Some(1_793_783_520), None),
                template("a:1", None, None),
                template("b:2", None, None),
            ]
        );
        assert_eq!(
            parse_template_listing(
                r#"{"images":[{"tag":"myimage:v1.0","id":"abc","created":1700000000,"size":683901918},{"repository":"<none>","tag":"<none>"}]}"#
            ),
            [template(
                "myimage:v1.0",
                Some(1_700_000_000),
                Some(683_901_918)
            )]
        );
        assert!(parse_template_listing("not json").is_empty());
        assert_eq!(
            parse_created("2026-11-04 10:12:00 +0100 CET"),
            Some(1_793_783_520)
        );
        assert_eq!(
            parse_created("2026-11-04 10:12:00.123456 +0100 CET"),
            Some(1_793_783_520)
        );
        assert_eq!(
            parse_created("2026-11-04T08:12:00-01:00"),
            Some(1_793_783_520)
        );
        assert_eq!(parse_created("1970-01-01T00:00:00Z"), Some(0));
        assert_eq!(parse_created("yesterday"), None);
    }

    #[test]
    fn network_check_flags_slow_and_failed_connections() {
        let fast = network_check(Engine::Docker, Probe::Connected(0.03)).unwrap();
        assert!(fast.ok);
        let slow = network_check(Engine::Docker, Probe::Connected(5.03)).unwrap();
        assert!(!slow.ok);
        assert!(slow.label.contains("5.0 s"), "{}", slow.label);
        assert!(slow.detail.unwrap().contains("time out"));
        let failed = network_check(Engine::Podman, Probe::Failed("timed out".into())).unwrap();
        assert!(!failed.ok && failed.detail.as_deref() == Some("timed out"));
        assert_eq!(network_check(Engine::Podman, Probe::Skipped), None);
    }

    #[test]
    fn exec_passes_env_by_name_only() {
        let req = LaunchRequest {
            cwd: "/Users/me/wt".into(),
            command: Some("exec claude".into()),
            interactive: true,
            stdin: false,
            env: vec![("CLAUDE_CODE_OAUTH_TOKEN".into(), "sk-secret".into())],
            session: None,
        };
        let args = exec_args("worki-wt-abc123", &req);
        assert_eq!(
            args,
            [
                "exec",
                "-it",
                "-w",
                "/Users/me/wt",
                "-e",
                "IS_SANDBOX=1",
                "-e",
                "CLAUDE_CODE_OAUTH_TOKEN",
                "worki-wt-abc123",
                "bash",
                "-lc",
                "exec claude"
            ]
        );
        assert!(!args.iter().any(|a| a.contains("sk-secret")));
        let script = LaunchRequest {
            interactive: false,
            stdin: false,
            command: Some("pnpm i".into()),
            ..req
        };
        assert_eq!(
            &exec_args("n", &script)[..3],
            ["exec", "-w", "/Users/me/wt"]
        );
    }

    #[test]
    fn streams_output_lines_and_reports_failures() {
        let mut lines = Vec::new();
        stream_lines(
            Command::new(crate::os::sh()).args(["-c", "echo one; echo two >&2"]),
            &mut |l| lines.push(l),
        )
        .unwrap();
        lines.sort();
        assert_eq!(lines, ["one", "two"]);
        let err = stream_lines(
            Command::new(crate::os::sh()).args(["-c", "echo boom >&2; exit 3"]),
            &mut |_| {},
        )
        .unwrap_err();
        assert!(err.to_string().contains("boom"));
    }

    #[test]
    fn parses_sbx_listing() {
        let json = r#"{"sandboxes":[{"name":"worki-a-1","status":"running","workspaces":["/a","/a/.git/hooks:ro"]},{"name":"claude-sam","status":"stopped"}]}"#;
        let l = parse_sbx_listing(json).unwrap();
        assert_eq!(
            l[0],
            Listed {
                name: "worki-a-1".into(),
                running: true,
                workdir: Some("/a".into())
            }
        );
        assert!(!l[1].running);
        assert!(parse_sbx_listing("{}").unwrap().is_empty());
        let list = r#"[{"name":"worki-sam-ec91ee","status":"stopped","workspaces":["/w"]}]"#;
        assert_eq!(
            parse_sbx_listing(list).unwrap(),
            [Listed {
                name: "worki-sam-ec91ee".into(),
                running: false,
                workdir: Some("/w".into()),
            }]
        );
        assert!(parse_sbx_listing("[]").unwrap().is_empty());
        assert!(parse_sbx_listing(r#"{"items":[]}"#).is_err());
        assert!(parse_sbx_listing(r#"[{"id":"x"}]"#).is_err());
    }

    /// Against the installed sbx: `cargo test -p worki-isolation sbx_is_compatible -- --ignored`.
    #[test]
    #[ignore]
    fn sbx_is_compatible() {
        let check = Container::new(Engine::Sbx, SANDBOX_KIT.into()).sbx_compatibility();
        assert!(check.ok, "{:?}: {:?}", check.label, check.detail);
    }

    #[test]
    fn finds_flags_missing_from_help() {
        let help = "Flags:\n      --name string   Name\n  -t, --template string   Image\n      --pull=missing";
        assert_eq!(
            missing_flags(help, &["--name", "--template", "--pull", "-q"]),
            ["-q"]
        );
        assert_eq!(missing_flags(help, &["--nam"]), ["--nam"]);
    }

    #[test]
    fn recognizes_a_missing_network_policy() {
        assert!(policy_missing(
            "creating the sandbox failed: error: global network policy has not been initialized\n  try: sbx policy init <allow-all|balanced|deny-all>"
        ));
        assert!(!policy_missing("creating the sandbox failed: unknown flag"));
    }

    #[test]
    fn recognizes_an_existing_environment() {
        let sbx = anyhow::anyhow!("creating the sandbox failed: error: sandbox 'worki-sam-ec91ee' already exists; connect to the existing sandbox");
        let docker = anyhow::anyhow!("creating the container failed: Conflict. The container name \"/worki-a\" is already in use by container \"abc\"");
        assert!(already_exists(&sbx) && already_exists(&docker));
        assert!(!already_exists(&anyhow::anyhow!(
            "creating the sandbox failed: unknown flag: -q"
        )));
    }

    #[test]
    fn parses_docker_and_podman_listings() {
        let docker = r#"{"Names":"worki-a-1","State":"running","Labels":"worki.workdir=/w/a,other=x"}
{"Names":"worki-b-2","State":"exited","Labels":""}"#;
        let d = parse_ps_listing(docker).unwrap();
        assert_eq!(
            d[0],
            Listed {
                name: "worki-a-1".into(),
                running: true,
                workdir: Some("/w/a".into())
            }
        );
        assert_eq!(
            d[1],
            Listed {
                name: "worki-b-2".into(),
                running: false,
                workdir: None
            }
        );

        let podman =
            r#"[{"Names":["worki-a-1"],"State":"running","Labels":{"worki.workdir":"/w/a"}}]"#;
        assert_eq!(
            parse_ps_listing(podman).unwrap()[0].workdir,
            Some("/w/a".into())
        );
        assert!(parse_ps_listing("").unwrap().is_empty());
        assert!(parse_ps_listing("[]").unwrap().is_empty());
    }

    #[test]
    fn parses_apple_container_listings() {
        let current = r#"[
  {"id":"worki-a-1","configuration":{"id":"worki-a-1","labels":{"worki.workdir":"/w/a"}},"status":{"state":"running","networks":[]}},
  {"id":"worki-b-2","configuration":{"id":"worki-b-2","labels":{}},"status":{"state":"stopped","networks":[]}}
]"#;
        assert_eq!(
            parse_apple_listing(current).unwrap(),
            vec![
                Listed {
                    name: "worki-a-1".into(),
                    running: true,
                    workdir: Some("/w/a".into())
                },
                Listed {
                    name: "worki-b-2".into(),
                    running: false,
                    workdir: None
                },
            ]
        );

        let older = r#"[{"configuration":{"id":"worki-c-3","labels":{"worki.workdir":"/w/c"}},"status":"running"}]"#;
        assert!(parse_apple_listing(older).unwrap()[0].running);
        assert!(parse_apple_listing("").unwrap().is_empty());
        assert!(parse_apple_listing("[]").unwrap().is_empty());
    }

    #[test]
    fn parses_apple_image_listings() {
        let json = r#"[
  {"id":"abc","configuration":{"name":"docker.io/library/worki-agent:1","creationDate":"2026-11-04T10:12:00Z","descriptor":{}},"variants":[{"size":1000},{"size":500}]},
  {"id":"def","configuration":{"name":"worki-snap:1","creationDate":815054400,"descriptor":{}},"variants":[]}
]"#;
        let images = parse_apple_image_listing(json);
        assert_eq!(images[0].name, "docker.io/library/worki-agent:1");
        assert_eq!(images[0].created, parse_created("2026-11-04T10:12:00Z"));
        assert_eq!(images[0].size, Some(1500));
        assert_eq!(images[1].created, Some(815_054_400 + 978_307_200));
        assert_eq!(images[1].size, None);
        assert!(parse_apple_image_listing("not json").is_empty());
    }
}
