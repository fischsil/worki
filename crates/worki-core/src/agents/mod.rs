//! Knowledge about specific agent CLIs: where their user config lives, which parts are safe to
//! copy into an isolated environment, and which token they authenticate with. Blocking; call from
//! a worker.

use std::path::{Path, PathBuf};

use anyhow::{Context, Result};
use serde_json::Value;
use worki_isolation::{
    host_which, Backend, BuiltInAgent, FileLogin, LoginEmail, TrustFormat, BUILT_IN_AGENTS,
};

use crate::model::JsonObject;

mod files;
mod identity;
#[cfg(test)]
mod tests;
mod trust;

pub use identity::*;
pub use trust::*;

/// The variable Claude Code signs in with a token from.
pub fn claude_sign_in_secret() -> Option<&'static str> {
    BuiltInAgent::of("claude").and_then(|a| a.token_secret)
}

/// Whether `name` is the variable an agent signs in with, which belongs to the isolation it was
/// signed in for, not to the secrets you manage.
pub fn is_sign_in_secret(name: &str) -> bool {
    BUILT_IN_AGENTS.iter().any(|a| a.token_secret == Some(name))
}

/// The config file `format` with `worktree` of the repository whose main checkout is `repo`
/// trusted, or `None` when it already is.
fn trusted(
    format: &TrustFormat,
    current: &str,
    repo: &Path,
    worktree: &Path,
) -> Result<Option<String>> {
    match format {
        TrustFormat::ClaudeJson => trusted_claude_json(current, worktree),
        TrustFormat::CodexToml => trusted_codex_config(current, worktree),
        TrustFormat::AntigravityJson => trusted_antigravity_workspaces(current, worktree),
        // Grok keys a linked worktree's trust on the main checkout.
        TrustFormat::GrokToml => trusted_grok_folders(current, &[worktree, repo]),
    }
}

pub(crate) fn home() -> Result<PathBuf> {
    dirs::home_dir().context("no home directory")
}

/// Makes the human's installation of `executable` usable inside the environment. Node-based
/// installs (`#!/usr/bin/env node`) also need `node`, which is shared the same way.
pub fn share_install(backend: &dyn Backend, executable: &str) -> Result<String> {
    let host = host_which(executable)
        .with_context(|| format!("`{executable}` is not installed for you"))?;
    backend.share_host_executable(executable, Path::new(&host))?;
    if needs_node(Path::new(&host)) && backend.which("node").is_none() {
        let node =
            host_which("node").context("this agent needs `node`, which isn't installed for you")?;
        backend.share_host_executable("node", Path::new(&node))?;
    }
    Ok(host)
}

fn needs_node(path: &Path) -> bool {
    let Ok(resolved) = path.canonicalize() else {
        return false;
    };
    let Ok(mut file) = std::fs::File::open(resolved) else {
        return false;
    };
    let mut head = [0u8; 128];
    let n = std::io::Read::read(&mut file, &mut head).unwrap_or(0);
    let head = String::from_utf8_lossy(&head[..n]);
    head.starts_with("#!") && head.lines().next().is_some_and(|l| l.contains("node"))
}

/// Settings left out of the host's when importing them: they run scripts from the host's home
/// folder, or restrict the agent where the isolation already confines it.
const NOT_IMPORTED: &[&str] = &[
    "hooks",
    "statusLine",
    "sandbox",
    "permissions.deny",
    "permissions.ask",
];

/// The host's own Claude Code settings (`~/.claude/settings.json`), without [`NOT_IMPORTED`].
pub fn host_claude_settings() -> Result<JsonObject> {
    let path = home()?.join(".claude/settings.json");
    let text = match std::fs::read_to_string(&path) {
        Ok(text) => text,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(JsonObject::new()),
        Err(e) => return Err(e).with_context(|| format!("reading {}", path.display())),
    };
    let mut settings: JsonObject =
        serde_json::from_str(&text).context("~/.claude/settings.json is not a JSON object")?;
    for path in NOT_IMPORTED {
        remove_path(&mut settings, path);
    }
    Ok(settings)
}

/// Removes a dotted key path such as `permissions.deny`, if it's there.
fn remove_path(settings: &mut JsonObject, path: &str) {
    let (parents, key) = path.rsplit_once('.').unwrap_or(("", path));
    let mut object = Some(settings);
    for part in parents.split('.').filter(|p| !p.is_empty()) {
        object = object
            .and_then(|o| o.get_mut(part))
            .and_then(Value::as_object_mut);
    }
    if let Some(object) = object {
        object.remove(key);
    }
}

/// Marks `worktree` as trusted in the agent's own config inside an isolated environment, where
/// nobody can answer the agent's trust question in a chat and the isolation already limits what
/// it reaches.
pub fn trust_worktree(
    backend: &dyn Backend,
    executable: &str,
    repo: &Path,
    worktree: &Path,
) -> Result<()> {
    let Some(trust) = BuiltInAgent::of(executable).and_then(|a| a.trust.as_ref()) else {
        return Ok(());
    };
    let file = Path::new(trust.file);
    let current = backend
        .read_home_file(file)?
        .map(|b| String::from_utf8_lossy(&b).into_owned())
        .unwrap_or_default();
    match trusted(&trust.format, &current, repo, worktree)? {
        Some(updated) => backend.write_home_file(file, updated.as_bytes()),
        None => Ok(()),
    }
}

/// Who the login file `file` of `agent` signs in as, for agents that note it there.
pub fn login_email(agent: &BuiltInAgent, file: &Path) -> Option<String> {
    let login: Value = serde_json::from_str(&std::fs::read_to_string(file).ok()?).ok()?;
    let email = match agent.login_email {
        LoginEmail::IdToken => {
            use base64::Engine as _;
            let token = login["tokens"]["id_token"].as_str()?;
            let payload = token.split('.').nth(1)?;
            let claims = base64::engine::general_purpose::URL_SAFE_NO_PAD
                .decode(payload.trim_end_matches('='))
                .ok()?;
            serde_json::from_slice::<Value>(&claims).ok()?["email"].clone()
        }
        LoginEmail::Field(field) => login[field].clone(),
        LoginEmail::EntryField(field) => login.as_object()?.values().next()?[field].clone(),
        LoginEmail::Asked | LoginEmail::Unknown => return None,
    };
    email.as_str().filter(|e| !e.is_empty()).map(str::to_owned)
}

/// What a project's or worktree's Claude Code folder takes over from the one it starts from.
const STARTING_FILES: [&str; 7] = [
    "settings.json",
    "CLAUDE.md",
    "skills",
    "agents",
    "commands",
    "output-styles",
    "plugins",
];
/// Marks a Claude Code folder as started, so what's deleted from it later stays deleted.
const STARTED: &str = ".worki-started";

/// Starts `own` as a Claude Code config folder, from `from` when given (the account's, or the
/// project's for a worktree). Once; later calls leave `own` alone.
pub fn start_claude_dir(own: &Path, from: Option<&Path>, paths: &[&Path]) -> Result<()> {
    if own.join(STARTED).exists() {
        return Ok(());
    }
    if let Some(from) = from {
        take_claude_files(own, from, paths)?;
    }
    files::write(own, STARTED, "")
}

/// Copies what `own` doesn't have yet from `from`: its settings, `CLAUDE.md`, skills, agents,
/// commands, output styles and plugins, and the history and memory Claude Code keeps for
/// `paths` and the folders under them.
fn take_claude_files(own: &Path, from: &Path, paths: &[&Path]) -> Result<()> {
    std::fs::create_dir_all(own)?;
    for name in STARTING_FILES {
        let (target, source) = (own.join(name), from.join(name));
        if target.symlink_metadata().is_err() && source.exists() {
            copy_all(&source, &target)?;
        }
    }
    let keys: Vec<String> = paths.iter().map(|p| claude_project_key(p)).collect();
    let mine = |name: &str| {
        keys.iter()
            .any(|k| name == k || name.starts_with(&format!("{k}-")))
    };
    let history = from.join("projects");
    if history.is_symlink() {
        return Ok(());
    }
    if let Ok(entries) = std::fs::read_dir(history) {
        let projects = own.join("projects");
        if projects.is_symlink() {
            worki_isolation::os::unlink(&projects)?;
        }
        std::fs::create_dir_all(&projects)?;
        for entry in entries.flatten() {
            let name = entry.file_name();
            let target = projects.join(&name);
            if mine(&name.to_string_lossy()) && target.symlink_metadata().is_err() {
                copy_all(&entry.path(), &target)?;
            }
        }
    }
    Ok(())
}

/// Marks an account folder that holds nothing but its login.
const TIDIED: &str = ".worki-tidied";

/// Account folders used to be every project's config folder. Gives each project in `projects`
/// (its folder and the paths it keeps history for) what it doesn't have yet from the account's,
/// then empties that down to the login. Once per account.
pub fn tidy_account_dir(account: &Path, projects: &[(PathBuf, Vec<&Path>)]) -> Result<()> {
    if account.join(TIDIED).exists() || !account.exists() {
        return Ok(());
    }
    account_login_dir(account)?;
    for (own, paths) in projects {
        take_claude_files(own, account, paths)?;
        if !own.join(STARTED).exists() {
            files::write(own, STARTED, "")?;
        }
    }
    for entry in std::fs::read_dir(account)?.flatten() {
        if entry.file_name() == "login" {
            continue;
        }
        let path = entry.path();
        let kind = entry.file_type()?;
        if kind.is_symlink() {
            worki_isolation::os::unlink(&path)?;
        } else if kind.is_dir() {
            std::fs::remove_dir_all(&path)?;
        } else {
            std::fs::remove_file(&path)?;
        }
    }
    std::fs::write(account.join(TIDIED), "")?;
    Ok(())
}

/// Who a Claude Code config folder's login is, from its `.claude.json`.
fn identity_in(config: &Path) -> Option<Identity> {
    let value = read_claude_json(config);
    let identity: Identity = ["oauthAccount", "userID"]
        .into_iter()
        .filter(|k| !value[k].is_null())
        .map(|k| (k.to_owned(), value[k].clone()))
        .collect();
    (!identity.is_empty()).then_some(identity)
}

type Identity = serde_json::Map<String, Value>;

/// Makes `dir`, an agent's folder, and links its login file `file` to the one in `login`, the
/// account's login folder; without an account, takes away a link left from one.
pub fn link_login(dir: &Path, file: &str, login: Option<&Path>) -> Result<()> {
    std::fs::create_dir_all(dir)?;
    let link = dir.join(file);
    match login {
        Some(login) => relink(&link, &login.join(file))?,
        None if link.is_symlink() => worki_isolation::os::unlink(&link)?,
        None => {}
    }
    Ok(())
}

/// Makes `link` a link to `target`, replacing what's there.
fn relink(link: &Path, target: &Path) -> Result<()> {
    if std::fs::read_link(link).ok().as_deref() == Some(target) {
        return Ok(());
    }
    match worki_isolation::os::unlink(link) {
        Err(e) if e.kind() != std::io::ErrorKind::NotFound => return Err(e.into()),
        _ => {}
    }
    worki_isolation::os::link(target, link)?;
    Ok(())
}

/// Starts `dir`, `agent`'s own folder on the Mac, from the config file it has in `home` once,
/// and has it keep its login in the login file there.
pub fn start_mac_agent_dir(agent: &BuiltInAgent, dir: &Path, home: &Path) -> Result<()> {
    std::fs::create_dir_all(dir)?;
    let Some(trust) = &agent.trust else {
        return Ok(());
    };
    let config = dir.join(trust.in_dir);
    if config.is_symlink() {
        worki_isolation::os::unlink(&config)?;
    }
    if !config.exists() {
        match std::fs::copy(home.join(trust.file), &config) {
            Err(e) if e.kind() != std::io::ErrorKind::NotFound => return Err(e.into()),
            _ => {}
        }
    }
    if let Some(FileLogin::Config(setting)) = agent.file_login {
        let current = files::read(dir, trust.in_dir)?.unwrap_or_default();
        let key = setting.split('=').next().unwrap_or(setting).trim();
        if !current.lines().any(|l| l.trim_start().starts_with(key)) {
            files::write(dir, trust.in_dir, &format!("{setting}\n{current}"))?;
        }
    }
    Ok(())
}

/// Makes `fake` a home folder that links to everything in `home`, except the agent folder at
/// `rel` in it, which links to `dir` instead: for an agent that can't be told its folder but
/// follows `HOME`. Run before each session, as `home` changes.
pub fn mirror_home(fake: &Path, home: &Path, rel: &str, dir: &Path) -> Result<()> {
    let parts: Vec<&str> = rel.split('/').filter(|p| !p.is_empty()).collect();
    mirror(fake, home, &parts, dir)
}

fn mirror(fake: &Path, real: &Path, rel: &[&str], dir: &Path) -> Result<()> {
    let Some((own, deeper)) = rel.split_first() else {
        anyhow::bail!("no agent folder to put in the home folder");
    };
    std::fs::create_dir_all(fake)?;
    for entry in std::fs::read_dir(real).into_iter().flatten().flatten() {
        let name = entry.file_name();
        if name == *own {
            continue;
        }
        let at = fake.join(&name);
        if std::fs::symlink_metadata(&at).is_err() {
            worki_isolation::os::link(&entry.path(), &at)?;
        }
    }
    for entry in std::fs::read_dir(fake)?.flatten() {
        let at = entry.path();
        let dangling = at.is_symlink() && !at.exists();
        if dangling && entry.file_name() != *own {
            worki_isolation::os::unlink(&at)?;
        }
    }
    let at = fake.join(own);
    if deeper.is_empty() {
        return relink(&at, dir);
    }
    if at.is_symlink() {
        worki_isolation::os::unlink(&at)?;
    }
    mirror(&at, &real.join(own), deeper, dir)
}

/// The folder name Claude Code keeps a path's history and memory under, in `projects/`.
fn claude_project_key(path: &Path) -> String {
    path.to_string_lossy()
        .chars()
        .map(|c| if c.is_ascii_alphanumeric() { c } else { '-' })
        .collect()
}

const CLAUDE_JSON: &str = ".claude.json";

/// A config folder's `.claude.json`, or an empty object.
fn read_claude_json(dir: &Path) -> Value {
    files::read(dir, CLAUDE_JSON)
        .ok()
        .flatten()
        .and_then(|s| serde_json::from_str(&s).ok())
        .filter(Value::is_object)
        .unwrap_or_else(|| Value::Object(Default::default()))
}

fn write_claude_json(dir: &Path, config: &Value) -> Result<()> {
    files::write(dir, CLAUDE_JSON, &serde_json::to_string_pretty(config)?)
}

fn copy_all(from: &Path, to: &Path) -> std::io::Result<()> {
    let meta = from.symlink_metadata()?;
    if meta.file_type().is_symlink() {
        worki_isolation::os::link(&std::fs::read_link(from)?, to)
    } else if meta.is_dir() {
        std::fs::create_dir_all(to)?;
        for entry in std::fs::read_dir(from)? {
            let entry = entry?;
            copy_all(&entry.path(), &to.join(entry.file_name()))?;
        }
        Ok(())
    } else {
        std::fs::copy(from, to).map(drop)
    }
}

/// The variable Antigravity takes a Gemini API key from.
pub const GEMINI_API_KEY: &str = "GEMINI_API_KEY";

pub fn has_gemini_api_key(env: &[(String, String)]) -> bool {
    env.iter()
        .any(|(name, value)| name == GEMINI_API_KEY && !value.is_empty())
}

/// Finds the token printed by `claude setup-token` in raw terminal output.
pub fn find_claude_token(output: &str) -> Option<String> {
    let text = strip_ansi(output);
    let start = text.find("sk-ant-oat")?;
    let token: String = text[start..]
        .chars()
        .take_while(|c| c.is_ascii_alphanumeric() || *c == '-' || *c == '_')
        .collect();
    (token.len() > 20).then_some(token)
}

/// Takes the finished lines out of terminal output collected in `pending`, trimmed, without
/// empty ones.
pub fn take_lines(pending: &mut String) -> Vec<String> {
    let mut lines = Vec::new();
    while let Some(i) = pending.find(['\n', '\r']) {
        let line: String = pending.drain(..=i).collect();
        let line = line.trim();
        if !line.is_empty() {
            lines.push(line.to_owned());
        }
    }
    lines
}

pub fn strip_ansi(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    let mut chars = s.chars().peekable();
    while let Some(c) = chars.next() {
        if c != '\x1b' {
            out.push(c);
            continue;
        }
        match chars.next() {
            Some('[') => {
                for c in chars.by_ref() {
                    if ('@'..='~').contains(&c) {
                        break;
                    }
                }
            }
            Some(']') => {
                while let Some(c) = chars.next() {
                    if c == '\x07' || (c == '\x1b' && chars.peek() == Some(&'\\')) {
                        chars.next_if_eq(&'\\');
                        break;
                    }
                }
            }
            _ => {}
        }
    }
    out
}
