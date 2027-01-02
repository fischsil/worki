//! Container isolation: one container (or Docker Sandboxes or Apple container microVM) per
//! worktree, run by `sbx`, `docker`, `podman` or Apple's `container`. Folders are bind-mounted at
//! the same absolute path, so git worktree pointers resolve unchanged inside; git metadata that
//! could make the human's own git run agent-written code is mounted read-only.

use crate::trace::Traced;
use std::collections::{BTreeMap, BTreeSet};
use std::ffi::OsStr;
use std::path::{Path, PathBuf};
use std::process::{Command, Output, Stdio};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::Mutex;

use anyhow::{bail, Context, Result};
use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::{
    check_output, command_path, ensure_relative, ensure_valid_env, file_contents, home_path,
    host_which, pack_home_files, stderr_text, Backend, Check, Fix, Isolation, Launch,
    LaunchRequest, Outdated, Resources, Template, Workspace, PROJECT_FOLDER, READ_FILE_SCRIPT,
    WRITE_FILE_SCRIPT,
};

mod account;
mod backend;
mod doctor;
mod lifecycle;
mod mounts;
mod parse;
mod sbx;
#[cfg(test)]
mod tests;

pub use account::{account_launch, account_login_dir, agent_login_launch, AccountRun, LOGIN_FILE};
use backend::*;
use doctor::*;
pub(crate) use mounts::container_path;
pub use mounts::sandbox_name;
use mounts::*;
pub use parse::short_image_name;
use parse::*;

/// sbx's kit for every sandbox: agents are installed on first use, not taken from sbx's agent
/// kits, whose proxy signs Claude Code in with sbx's own login over the account's.
pub const SANDBOX_KIT: &str = "shell";
/// Built locally by "Set up" for Docker, Podman and Apple containers.
pub const DEFAULT_CONTAINER_IMAGE: &str = "worki-agent:1";
pub const CLAUDE_INSTALLER: &str = "curl -fsSL https://claude.ai/install.sh | bash";
const AGENT_CONTAINERFILE: &str = include_str!("../worki-agent.Containerfile");

/// Environments worki creates; anything else belongs to the user and is never touched.
const NAME_PREFIX: &str = "worki-";

use crate::os::{
    AGENT_LOGIN_IN_FILE, DOCKER_SLOW_NETWORK_HINT, ENGINES_IN_VM, INSTALL_PODMAN, PROGRAM_DIRS,
};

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

    /// Options for `run` with the worktree's mounts. SELinux (Fedora, RHEL) denies containers
    /// the user's files unless they are relabelled, which `:z` would do on the host for good;
    /// worki turns labelling off for its containers instead (ADR 0004).
    fn mount_options(self) -> &'static [&'static str] {
        match self {
            Engine::Docker | Engine::Podman => &["--security-opt", "label=disable"],
            Engine::Sbx | Engine::Apple => &[],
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
        let mut foreign = None;
        let found = PROGRAM_DIRS
            .iter()
            .map(|dir| Path::new(dir).join(name))
            .filter(|p| p.is_file())
            .chain(host_which(name).map(PathBuf::from))
            .find(|p| {
                let ours = self.is_ours(p);
                if !ours {
                    foreign.get_or_insert_with(|| p.clone());
                }
                ours
            });
        match (found, foreign) {
            (Some(path), _) => Ok(path),
            (None, Some(other)) => bail!(
                "{} is not installed: {} is another program with the same name",
                self.display(),
                other.display()
            ),
            (None, None) => bail!("{} is not installed", self.display()),
        }
    }

    /// Other tools ship a binary called `sbx` too; Docker's answers `sbx version`.
    fn is_ours(self, path: &Path) -> bool {
        static SEEN: Mutex<BTreeMap<PathBuf, bool>> = Mutex::new(BTreeMap::new());
        if self != Engine::Sbx {
            return true;
        }
        if let Some(&ours) = SEEN.lock().unwrap().get(path) {
            return ours;
        }
        let ours = crate::os::command(&path.to_string_lossy(), ["version"])
            .stdin(Stdio::null())
            .stderr(Stdio::null())
            .traced()
            .output()
            .is_ok_and(|out| {
                out.status.success()
                    && String::from_utf8_lossy(&out.stdout).starts_with("sbx version")
            });
        SEEN.lock().unwrap().insert(path.to_owned(), ours);
        ours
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

    /// Removes the environments whose worktree folder is `missing`, from every installed, running
    /// engine. Returns the removed ones, and one message per engine that failed.
    pub fn release_missing(missing: impl Fn(&Path) -> bool) -> (Vec<String>, Vec<String>) {
        let mut removed = Vec::new();
        let mut problems = Vec::new();
        for engine in Engine::ALL {
            let c = Self::new(engine, String::new());
            if c.engine.binary().is_err() || !c.engine_running() {
                continue;
            }
            let released = c.list().and_then(|listed| {
                let names: Vec<String> = listed
                    .into_iter()
                    .filter(|l| l.workdir.as_deref().is_some_and(&missing))
                    .map(|l| l.name)
                    .collect();
                c.remove_all(&names, &format!("removing {}s", engine.noun()))?;
                Ok(names)
            });
            match released {
                Ok(names) => removed.extend(names),
                Err(e) => problems.push(format!("{}: {e:#}", engine.display())),
            }
        }
        (removed, problems)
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
        let program = self.engine.binary()?;
        let mut cmd = Command::new(&program);
        cmd.stdin(Stdio::null()).env("PATH", path_for(&program)?);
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
}

/// The `PATH` for `program`, with the programs installed next to it: Docker finds its
/// credential helpers there, and an app started from the Dock only gets the system's `PATH`.
fn path_for(program: &Path) -> Result<String> {
    let inherited = std::env::var_os("PATH").unwrap_or_default();
    let dirs = program
        .parent()
        .map(Path::to_path_buf)
        .into_iter()
        .chain(std::env::split_paths(&inherited))
        .chain(PROGRAM_DIRS.iter().map(PathBuf::from));
    Ok(std::env::join_paths(dirs)?.to_string_lossy().into_owned())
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

/// Each Apple container is a VM with 1 GB by default, too little for agents running builds.
const APPLE_MEMORY_GB: u32 = 4;

impl Drop for AccountRun {
    fn drop(&mut self) {
        if let Some((engine, name)) = &self.container {
            engine
                .remove_all(std::slice::from_ref(name), "removing the account container")
                .ok();
        }
    }
}
