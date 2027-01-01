use crate::os::{self, Mode};
use crate::trace::Traced;
use std::path::{Path, PathBuf};
use std::process::Stdio;

use anyhow::Context;
use serde::{Deserialize, Serialize};

use crate::ssh::shell_quote;
use crate::{
    command_path, ensure_relative, Backend, BuiltInAgent, Check, DirEnv, Isolation, Launch,
    LaunchRequest, Workspace, BUILT_IN_AGENTS,
};

/// Resolves `command` the way the human's own terminal would (login + interactive shell, so
/// version managers initialised in rc files are honoured).
pub fn host_which(command: &str) -> Option<String> {
    let out = os::command(
        &os::user_shell(),
        ["-l", "-i", "-c", "command -v \"$1\"", "_", command],
    )
    .stdin(Stdio::null())
    .stderr(Stdio::null())
    .traced()
    .output()
    .ok()?;
    command_path(&out).map(|path| os::native_path(&path))
}

/// Runs agents as the human user, with no boundary at all.
pub struct NoIsolation;

pub(crate) fn shell_args(req: &LaunchRequest) -> Vec<String> {
    let mut args = vec!["-l".to_string()];
    if let Some(command) = &req.command {
        if req.interactive {
            args.push("-i".into());
        }
        args.push("-c".into());
        args.push(command.clone());
    }
    args
}

impl Backend for NoIsolation {
    fn isolation(&self) -> Isolation {
        Isolation::None
    }

    fn launch(&self, req: &LaunchRequest) -> anyhow::Result<Launch> {
        let mut launch = with_mac_agents(&mac_agents_store(), req);
        if !req.interactive {
            if let Some(path) = os::login_path() {
                launch.env.insert(0, ("PATH".into(), path));
            }
        }
        Ok(launch)
    }

    fn grant_access(&self, ws: &Workspace) -> anyhow::Result<()> {
        record_mac_agents(&mac_agents_store(), ws)
    }

    fn doctor(&self, _ws: Option<&Workspace>) -> Vec<Check> {
        Vec::new()
    }

    fn which(&self, command: &str) -> Option<String> {
        host_which(command)
    }

    fn home(&self) -> Option<PathBuf> {
        dirs::home_dir()
    }

    fn write_home_file(&self, path: &Path, data: &[u8]) -> anyhow::Result<()> {
        write_private(&self.home().context("no home folder")?, path, data)
    }
}

fn write_private(home: &Path, path: &Path, data: &[u8]) -> anyhow::Result<()> {
    ensure_relative(path)?;
    let file = home.join(path);
    if let Some(dir) = file.parent().filter(|dir| !dir.exists()) {
        std::fs::create_dir_all(dir)?;
        os::set_mode(dir, Mode::Private)?;
    }
    std::fs::write(&file, data)?;
    os::set_mode(&file, Mode::Private)?;
    Ok(())
}

/// The variables that tell a project's agents on the Mac their own folders. Recorded per
/// worktree by `grant_access` and applied by every `launch` there, with the folder of wrappers
/// beside it, for agents that can't be told theirs, first on `PATH` of commands.
#[derive(Debug, Default, Serialize, Deserialize)]
struct MacAgents {
    env: Vec<(String, String)>,
}

fn mac_agents_store() -> PathBuf {
    crate::data_dir().join("mac-agents")
}

fn mac_agents_file(store: &Path, place: &Path) -> PathBuf {
    store.join(format!("{:016x}.json", crate::fnv1a(place)))
}

/// The home folder of its own that `executable`, an agent that can't be told its folder, gets on
/// the Mac next to `dir`, its folder: it links to everything in yours but its folder, which is
/// `dir`.
pub fn mac_agent_home(dir: &Path, executable: &str) -> PathBuf {
    dir.with_file_name(format!("{executable}-home"))
}

/// Records what `ws`'s agents with an account's login get on the Mac. Their folders, and the
/// home folders of their own, must be ready.
fn record_mac_agents(store: &Path, ws: &Workspace) -> anyhow::Result<()> {
    let place = ws.worktree.as_deref().unwrap_or(&ws.repo);
    let file = mac_agents_file(store, place);
    let bin = file.with_extension("bin");
    let mut agents = MacAgents::default();
    let mut wrapped = false;
    for agent in BUILT_IN_AGENTS {
        let exe = agent.executable;
        let (Some(dir), true) = (ws.agent_dirs.get(exe), ws.logins.contains_key(exe)) else {
            continue;
        };
        let var = agent.dir_env.name();
        agents.env.push((var.into(), dir.to_string_lossy().into()));
        if let DirEnv::Linked(_) = agent.dir_env {
            std::fs::create_dir_all(&bin)?;
            let wrapper = bin.join(exe);
            std::fs::write(&wrapper, wrapper_script(agent, &bin, dir))?;
            os::set_mode(&wrapper, Mode::Executable)?;
            wrapped = true;
        } else if let Some((var, value)) = agent.file_login_env() {
            agents.env.push((var.into(), value.into()));
        }
    }
    if !wrapped {
        remove(std::fs::remove_dir_all(&bin))?;
    }
    if agents.env.is_empty() {
        return remove(std::fs::remove_file(&file));
    }
    std::fs::create_dir_all(store)?;
    std::fs::write(&file, serde_json::to_vec(&agents)?)?;
    Ok(())
}

fn remove(removed: std::io::Result<()>) -> anyhow::Result<()> {
    match removed {
        Err(e) if e.kind() != std::io::ErrorKind::NotFound => Err(e.into()),
        _ => Ok(()),
    }
}

/// Runs `agent` with the home folder of its own, leaving `bin`, where it is, off `PATH` so it
/// finds the agent itself.
fn wrapper_script(agent: &BuiltInAgent, bin: &Path, dir: &Path) -> String {
    let prefix = shell_quote(&format!("{}:", os::shell_path(bin)));
    let home = os::quoted_path(&mac_agent_home(dir, agent.executable));
    let file_login = agent
        .file_login_env()
        .map(|(var, value)| format!("export {var}={value}\n"))
        .unwrap_or_default();
    format!(
        "#!/bin/sh\nPATH=${{PATH#{prefix}}}\nexport HOME={home}\n{file_login}exec {} \"$@\"\n",
        agent.executable
    )
}

/// `req` with what the agents of the worktree it runs in, or of a folder above, get.
fn with_mac_agents(store: &Path, req: &LaunchRequest) -> Launch {
    let (file, json) = req
        .cwd
        .ancestors()
        .map(|place| mac_agents_file(store, place))
        .find_map(|file| std::fs::read(&file).ok().map(|json| (file, json)))
        .unzip();
    let agents: MacAgents = json
        .and_then(|json| serde_json::from_slice(&json).ok())
        .unwrap_or_default();
    let bin = file.map(|f| f.with_extension("bin")).filter(|b| b.is_dir());
    let mut req = req.clone();
    if let (Some(bin), Some(command)) = (&bin, &req.command) {
        req.command = Some(format!(
            "export PATH={}:\"$PATH\"; {command}",
            os::quoted_path(bin)
        ));
    }
    let mut env = agents.env;
    env.extend(req.env.iter().cloned());
    Launch {
        program: os::user_shell(),
        args: shell_args(&req),
        env,
        clear_env: false,
        cwd: req.cwd.clone(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn req(command: Option<&str>, interactive: bool) -> LaunchRequest {
        LaunchRequest {
            cwd: "/w".into(),
            command: command.map(Into::into),
            interactive,
            stdin: false,
            env: vec![("A".into(), "1".into())],
            session: None,
        }
    }

    #[test]
    fn builds_login_shell_invocations() {
        assert_eq!(shell_args(&req(None, true)), ["-l"]);
        assert_eq!(
            shell_args(&req(Some("exec claude"), true)),
            ["-l", "-i", "-c", "exec claude"]
        );
        assert_eq!(
            shell_args(&req(Some("pnpm i"), false)),
            ["-l", "-c", "pnpm i"]
        );
        let l = with_mac_agents(Path::new("/nonexistent"), &req(None, true));
        assert!(!l.clear_env);
        assert_eq!(l.env, [("A".to_string(), "1".to_string())]);
    }

    #[test]
    fn writes_only_below_the_home_folder() {
        let home = tempfile::tempdir().unwrap();
        write_private(home.path(), Path::new("a/b/it's $(x).bin"), b"\0data").unwrap();
        let written = std::fs::read(home.path().join("a/b/it's $(x).bin")).unwrap();
        assert_eq!(written, b"\0data");
        assert!(write_private(home.path(), Path::new("../out"), b"").is_err());
    }

    #[test]
    fn gives_launches_in_the_worktree_the_agents_folders_it_was_granted() {
        let store = tempfile::tempdir().unwrap();
        let ws = Workspace {
            repo: "/r".into(),
            kind: crate::ProjectKind::Git,
            worktree_root: "/wt".into(),
            worktree: Some("/w".into()),
            agent_dirs: [
                ("codex", "/p/codex"),
                ("agy", "/p/agy"),
                ("claude", "/p/claude"),
            ]
            .map(|(a, d)| (a.to_owned(), PathBuf::from(d)))
            .into(),
            logins: [("codex", "/l/codex"), ("agy", "/l/agy")]
                .map(|(a, d)| (a.to_owned(), PathBuf::from(d)))
                .into(),
            shared_folder: None,
            resources: Default::default(),
            protected: Vec::new(),
            outdated: crate::Outdated::Keep,
        };
        record_mac_agents(store.path(), &ws).unwrap();

        let mut inside = req(Some("agy acp"), false);
        inside.cwd = "/w/sub".into();
        let l = with_mac_agents(store.path(), &inside);
        assert_eq!(
            l.env,
            [
                ("CODEX_HOME".to_string(), "/p/codex".to_string()),
                ("WORKI_AGY_DIR".to_string(), "/p/agy".to_string()),
                ("A".to_string(), "1".to_string())
            ]
        );
        let bin = mac_agents_file(store.path(), Path::new("/w")).with_extension("bin");
        assert!(l.args[2].starts_with(&format!("export PATH='{}':", os::shell_path(&bin))));
        let wrapper = std::fs::read_to_string(bin.join("agy")).unwrap();
        assert!(wrapper.contains("export HOME='/p/agy-home'"));
        assert!(wrapper.contains("export AGY_CLI_FORCE_FILE_TOKEN_STORAGE=1"));

        let mut outside = req(Some("agy acp"), false);
        outside.cwd = "/other".into();
        let elsewhere = with_mac_agents(store.path(), &outside);
        assert_eq!(elsewhere.args[2], "agy acp");

        record_mac_agents(
            store.path(),
            &Workspace {
                logins: Default::default(),
                ..ws
            },
        )
        .unwrap();
        assert_eq!(with_mac_agents(store.path(), &inside).args[2], "agy acp");
        assert!(!bin.exists());
    }
}
