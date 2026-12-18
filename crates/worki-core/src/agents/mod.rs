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
    let Some(trust) = BuiltInAgent::of(executable).map(|a| &a.trust) else {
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
        LoginEmail::Asked => return None,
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
    match from {
        Some(from) => take_claude_files(own, from, paths)?,
        None => std::fs::create_dir_all(own)?,
    }
    std::fs::write(own.join(STARTED), "")?;
    Ok(())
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
    if let Ok(entries) = std::fs::read_dir(from.join("projects")) {
        std::fs::create_dir_all(own.join("projects"))?;
        for entry in entries.flatten() {
            let name = entry.file_name();
            let target = own.join("projects").join(&name);
            if mine(&name.to_string_lossy()) && !target.exists() {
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
            std::fs::write(own.join(STARTED), "")?;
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
    let config = dir.join(agent.trust.in_dir);
    if !config.exists() {
        match std::fs::copy(home.join(agent.trust.file), &config) {
            Err(e) if e.kind() != std::io::ErrorKind::NotFound => return Err(e.into()),
            _ => {}
        }
    }
    if let Some(FileLogin::Config(setting)) = agent.file_login {
        let current = std::fs::read_to_string(&config).unwrap_or_default();
        let key = setting.split('=').next().unwrap_or(setting).trim();
        if !current.lines().any(|l| l.trim_start().starts_with(key)) {
            std::fs::write(&config, format!("{setting}\n{current}"))?;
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

/// Who a login is, kept beside it in its folder so the two always change together.
const IDENTITY: &str = "identity.json";

/// The account's login folder (see [`worki_isolation::account_login_dir`]), with who the login
/// is moved in from where an earlier version kept it, the account's `.claude.json`.
pub fn account_login_dir(account: &Path) -> Result<PathBuf> {
    let login = worki_isolation::account_login_dir(account)?;
    if let Some(identity) = identity_in(account) {
        if !login.join(IDENTITY).exists() {
            store_identity(&login, &identity)?;
        }
        std::fs::remove_file(account.join(".claude.json"))?;
    }
    Ok(login)
}

fn stored_identity(login: &Path) -> Option<Identity> {
    let text = std::fs::read_to_string(login.join(IDENTITY)).ok()?;
    serde_json::from_str::<Value>(&text)
        .ok()?
        .as_object()
        .filter(|m| !m.is_empty())
        .cloned()
}

fn store_identity(login: &Path, identity: &Identity) -> Result<()> {
    std::fs::create_dir_all(login)?;
    let text = serde_json::to_string_pretty(&Value::Object(identity.clone()))?;
    std::fs::write(login.join(IDENTITY), text)?;
    Ok(())
}

/// Keeps who `config` (the throwaway folder a sign-in through worki ran with) signed in as next
/// to the login it wrote.
pub fn keep_login_identity(login: &Path, config: &Path) -> Result<()> {
    match identity_in(config) {
        Some(identity) => store_identity(login, &identity),
        None => Ok(()),
    }
}

/// Puts who the login is into the config folder `own`, where Claude Code looks for it.
pub fn copy_login_identity(login: &Path, own: &Path) -> Result<()> {
    let Some(identity) = stored_identity(login) else {
        return Ok(());
    };
    let mut config = read_claude_json(own);
    if identity.iter().all(|(k, v)| config[k] == *v) {
        return Ok(());
    }
    for (k, v) in identity {
        config[k] = v;
    }
    write_claude_json(own, &config)
}

/// Prints Claude's profile of the login in `$CLAUDE_SECURESTORAGE_CONFIG_DIR`: who its token
/// signs in as, whatever `.claude.json` says. Run where the login is mounted, so the token never
/// leaves it; prints nothing when the token has expired.
pub const LOGIN_PROFILE_SCRIPT: &str = r#"token=$(tr -d '\n' < "$CLAUDE_SECURESTORAGE_CONFIG_DIR/.credentials.json" | grep -o '"claudeAiOauth"[^}]*' | sed -n 's/.*"accessToken"[[:space:]]*:[[:space:]]*"\([^"]*\)".*/\1/p'); [ -n "$token" ] && printf 'Authorization: Bearer %s' "$token" | curl -fsS -m 10 -H @- https://api.anthropic.com/api/oauth/profile; true"#;

/// Whose a login is: the organization it signs in to, and its email when known.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Owner {
    pub organization: String,
    pub email: Option<String>,
}

impl Owner {
    fn of(identity: &Identity) -> Option<Self> {
        let account = identity.get("oauthAccount")?;
        Some(Self {
            organization: account["organizationUuid"].as_str()?.to_owned(),
            email: account["emailAddress"].as_str().map(str::to_owned),
        })
    }

    pub fn name(&self) -> &str {
        self.email.as_deref().unwrap_or("another account")
    }
}

/// Who signed in with `config` as Claude Code's folder, as Claude Code wrote it there.
pub fn config_owner(config: &Path) -> Option<Owner> {
    Owner::of(&identity_in(config)?)
}

/// Who the login was signed in as through worki, kept beside it.
pub fn login_owner(login: &Path) -> Option<Owner> {
    Owner::of(&stored_identity(login)?)
}

/// Who `profile` (the output of [`LOGIN_PROFILE_SCRIPT`]) says the login signs in as, when that
/// is another organization than [`login_owner`]'s: its email, or its organization's name.
pub fn foreign_login(login: &Path, profile: &Value) -> Option<String> {
    let org = profile["organization"]["uuid"].as_str()?;
    if login_owner(login)?.organization == org {
        return None;
    }
    let who = profile["account"]["email"]
        .as_str()
        .or(profile["organization"]["name"].as_str())
        .unwrap_or("another organization");
    Some(who.to_owned())
}

/// Puts who the login is into each of `configs` that exists.
pub fn give_login_identity(login: &Path, configs: &[PathBuf]) -> Result<()> {
    for dir in configs.iter().filter(|d| d.exists()) {
        copy_login_identity(login, dir)?;
    }
    Ok(())
}

/// The folder name Claude Code keeps a path's history and memory under, in `projects/`.
fn claude_project_key(path: &Path) -> String {
    path.to_string_lossy()
        .chars()
        .map(|c| if c.is_ascii_alphanumeric() { c } else { '-' })
        .collect()
}

/// A config folder's `.claude.json`, or an empty object.
fn read_claude_json(dir: &Path) -> Value {
    std::fs::read_to_string(dir.join(".claude.json"))
        .ok()
        .and_then(|s| serde_json::from_str(&s).ok())
        .filter(Value::is_object)
        .unwrap_or_else(|| Value::Object(Default::default()))
}

fn write_claude_json(dir: &Path, config: &Value) -> Result<()> {
    std::fs::create_dir_all(dir)?;
    std::fs::write(
        dir.join(".claude.json"),
        serde_json::to_string_pretty(config)?,
    )?;
    Ok(())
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

/// Answers the trust question of the agent `executable` for `worktree` in `dir`, the folder it's
/// given in place of the one in its home folder.
pub fn trust_in_agent_dir(
    executable: &str,
    dir: &Path,
    repo: &Path,
    worktree: &Path,
) -> Result<()> {
    let Some(trust) = BuiltInAgent::of(executable).map(|a| &a.trust) else {
        return Ok(());
    };
    let file = dir.join(trust.in_dir);
    let current = std::fs::read_to_string(&file).unwrap_or_default();
    if let Some(trusted) = trusted(&trust.format, &current, repo, worktree)? {
        std::fs::create_dir_all(dir)?;
        std::fs::write(&file, trusted)?;
    }
    Ok(())
}

/// `~/.claude.json` with `worktree`'s trust question answered, or `None` when it already is.
fn trusted_claude_json(current: &str, worktree: &Path) -> Result<Option<String>> {
    let mut json: Value = serde_json::from_str(current)
        .ok()
        .filter(Value::is_object)
        .unwrap_or_else(|| Value::Object(Default::default()));
    let key = worktree.to_string_lossy();
    if json["hasCompletedOnboarding"] == true
        && json["projects"][key.as_ref()]["hasTrustDialogAccepted"] == true
    {
        return Ok(None);
    }
    json["hasCompletedOnboarding"] = Value::Bool(true);
    json["projects"][key.as_ref()]["hasTrustDialogAccepted"] = Value::Bool(true);
    Ok(Some(serde_json::to_string_pretty(&json)?))
}

/// Codex's `config.toml` with `worktree` as a trusted project, written the way Codex records it,
/// or `None` when it already is.
fn trusted_codex_config(current: &str, worktree: &Path) -> Result<Option<String>> {
    let path = worktree.to_string_lossy().into_owned();
    let mut record = toml::Table::new();
    record.insert("trust_level".into(), "trusted".into());
    let mut projects = toml::Table::new();
    projects.insert(path.clone(), record.into());
    let mut doc = toml::Table::new();
    doc.insert("projects".into(), projects.into());
    let block = toml::to_string(&doc)?;
    let already = match current.parse::<toml::Table>() {
        Ok(parsed) => parsed.get("projects").and_then(|p| p.get(&path)).is_some(),
        Err(_) => block
            .lines()
            .next()
            .is_some_and(|header| current.contains(header)),
    };
    Ok((!already).then(|| format!("{current}\n{block}")))
}

/// Antigravity CLI's `settings.json` with `worktree` among its `trustedWorkspaces`, or `None`
/// when it already is.
fn trusted_antigravity_workspaces(current: &str, worktree: &Path) -> Result<Option<String>> {
    let mut json: Value = serde_json::from_str(current)
        .ok()
        .filter(Value::is_object)
        .unwrap_or_else(|| Value::Object(Default::default()));
    let path = Value::from(worktree.to_string_lossy());
    let trusted = json["trustedWorkspaces"].as_array_mut();
    match trusted {
        Some(trusted) if trusted.contains(&path) => return Ok(None),
        Some(trusted) => trusted.push(path),
        None => json["trustedWorkspaces"] = Value::Array(vec![path]),
    }
    Ok(Some(serde_json::to_string_pretty(&json)?))
}

/// Grok's `trusted_folders.toml` with each of `folders` trusted, or `None` when they already are.
fn trusted_grok_folders(current: &str, folders: &[&Path]) -> Result<Option<String>> {
    let mut doc: toml::Table = current.parse().unwrap_or_default();
    let table = doc
        .entry("folders")
        .or_insert_with(|| toml::Value::Table(Default::default()));
    let toml::Value::Table(trusted) = table else {
        anyhow::bail!("`folders` in Grok's trusted_folders.toml isn't a table");
    };
    let mut changed = false;
    for folder in folders {
        let key = folder.to_string_lossy().into_owned();
        if trusted.get(&key).and_then(|f| f.get("trusted")) == Some(&toml::Value::Boolean(true)) {
            continue;
        }
        let mut record = toml::Table::new();
        record.insert("trusted".into(), true.into());
        trusted.insert(key, record.into());
        changed = true;
    }
    Ok(changed.then(|| toml::to_string(&doc)).transpose()?)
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn starts_the_project_folder_from_the_account_once() {
        let root = tempfile::tempdir().unwrap();
        let (account, own) = (root.path().join("account"), root.path().join("own"));
        let write = |p: PathBuf, text: &str| {
            std::fs::create_dir_all(p.parent().unwrap()).unwrap();
            std::fs::write(p, text).unwrap();
        };
        write(account.join("skills/review/SKILL.md"), "review");
        write(account.join("settings.json"), r#"{"model":"opus"}"#);
        write(account.join(".credentials.json"), "secret");
        write(account.join("projects/-r-sam/memory/MEMORY.md"), "sam");
        write(account.join("projects/-w-sam-feat/1.jsonl"), "feat");
        write(
            account.join("projects/-r-sam2/memory/MEMORY.md"),
            "other repo",
        );
        write(account.join("projects/-r-other/1.jsonl"), "other");

        start_claude_dir(
            &own,
            Some(&account),
            &[Path::new("/r/sam"), Path::new("/w/sam")],
        )
        .unwrap();
        let read = |p: &str| std::fs::read_to_string(own.join(p)).unwrap();
        assert_eq!(read("settings.json"), r#"{"model":"opus"}"#);
        assert_eq!(read("skills/review/SKILL.md"), "review");
        assert_eq!(read("projects/-r-sam/memory/MEMORY.md"), "sam");
        assert_eq!(read("projects/-w-sam-feat/1.jsonl"), "feat");
        assert!(!own.join("projects/-r-sam2").exists());
        assert!(!own.join("projects/-r-other").exists());
        assert!(!own.join(".credentials.json").exists());

        std::fs::remove_file(own.join("settings.json")).unwrap();
        start_claude_dir(&own, Some(&account), &[Path::new("/r/sam")]).unwrap();
        assert!(!own.join("settings.json").exists());
    }

    #[test]
    fn tidying_an_account_hands_its_files_to_its_projects_first() {
        let root = tempfile::tempdir().unwrap();
        let (account, own) = (root.path().join("account"), root.path().join("own"));
        let write = |p: PathBuf, text: &str| {
            std::fs::create_dir_all(p.parent().unwrap()).unwrap();
            std::fs::write(p, text).unwrap();
        };
        write(account.join(".credentials.json"), "login");
        write(
            account.join(".claude.json"),
            r#"{"oauthAccount":{"emailAddress":"a@b.c"},"userID":"u1","projects":{"/r/sam":{}}}"#,
        );
        write(account.join("settings.json"), "account");
        write(account.join("plugins/p/plugin.json"), "plugin");
        write(account.join("projects/-r-sam/1.jsonl"), "history");
        write(account.join("projects/-r-gone/1.jsonl"), "removed project");
        write(account.join("cache/x"), "cache");
        write(own.join("settings.json"), "project");
        write(own.join(STARTED), "");

        let projects = [(own.clone(), vec![Path::new("/r/sam")])];
        tidy_account_dir(&account, &projects).unwrap();

        let read = |p: PathBuf| std::fs::read_to_string(p).unwrap();
        assert_eq!(read(own.join("settings.json")), "project");
        assert_eq!(read(own.join("plugins/p/plugin.json")), "plugin");
        assert_eq!(read(own.join("projects/-r-sam/1.jsonl")), "history");
        assert_eq!(read(account.join("login/.credentials.json")), "login");
        let mut left: Vec<String> = std::fs::read_dir(&account)
            .unwrap()
            .map(|e| e.unwrap().file_name().to_string_lossy().into_owned())
            .collect();
        left.sort();
        assert_eq!(left, [TIDIED, "login"]);
        let identity: Value =
            serde_json::from_str(&read(account.join("login").join(IDENTITY))).unwrap();
        assert_eq!(identity["oauthAccount"]["emailAddress"], "a@b.c");
        assert_eq!(identity["userID"], "u1");
        assert!(identity["projects"].is_null());

        write(account.join("settings.json"), "written by a later sign-in");
        tidy_account_dir(&account, &projects).unwrap();
        assert!(account.join("settings.json").exists(), "only once");
    }

    fn claude_json(dir: &Path, identity: &str) {
        std::fs::create_dir_all(dir).unwrap();
        std::fs::write(
            dir.join(".claude.json"),
            format!(r#"{{"oauthAccount":{{"emailAddress":"{identity}"}},"numStartups":1}}"#),
        )
        .unwrap();
    }

    fn email(dir: &Path) -> Value {
        read_claude_json(dir)["oauthAccount"]["emailAddress"].clone()
    }

    #[test]
    fn a_sign_in_keeps_who_it_is_beside_the_login() {
        let root = tempfile::tempdir().unwrap();
        let (login, scratch) = (root.path().join("login"), root.path().join("scratch"));
        claude_json(&scratch, "a@b.c");
        keep_login_identity(&login, &scratch).unwrap();
        assert_eq!(
            stored_identity(&login).map(Value::Object),
            Some(serde_json::json!({"oauthAccount":{"emailAddress":"a@b.c"}}))
        );
    }

    #[test]
    fn a_folder_left_from_another_account_gets_the_logins_identity_back() {
        let root = tempfile::tempdir().unwrap();
        let (login, project) = (root.path().join("login"), root.path().join("project"));
        claude_json(&root.path().join("first"), "mine@b.c");
        keep_login_identity(&login, &root.path().join("first")).unwrap();
        claude_json(&project, "other@b.c");
        copy_login_identity(&login, &project).unwrap();
        assert_eq!(email(&project), "mine@b.c");
        assert_eq!(
            stored_identity(&login).unwrap()["oauthAccount"]["emailAddress"],
            "mine@b.c"
        );
    }

    #[test]
    fn a_login_of_another_organization_is_told_apart() {
        let root = tempfile::tempdir().unwrap();
        let (login, scratch) = (root.path().join("login"), root.path().join("scratch"));
        write_claude_json(
            &scratch,
            &serde_json::json!({"oauthAccount":{"emailAddress":"me@home.org","organizationUuid":"home"}}),
        )
        .unwrap();
        keep_login_identity(&login, &scratch).unwrap();
        let profile = |org: &str| serde_json::json!({"account":{"email":"me@work.org"},"organization":{"uuid":org}});
        assert_eq!(foreign_login(&login, &profile("home")), None);
        assert_eq!(
            foreign_login(&login, &profile("work")).as_deref(),
            Some("me@work.org")
        );
        assert_eq!(foreign_login(&login, &Value::Null), None);
    }

    #[test]
    fn the_identity_moves_in_beside_the_login() {
        let root = tempfile::tempdir().unwrap();
        let account = root.path().join("account");
        claude_json(&account, "a@b.c");
        std::fs::write(account.join(TIDIED), "").unwrap();
        let login = account_login_dir(&account).unwrap();
        assert_eq!(
            stored_identity(&login).unwrap()["oauthAccount"]["emailAddress"],
            "a@b.c"
        );
        assert!(!account.join(".claude.json").exists());
    }

    #[test]
    fn a_worktree_starts_from_the_project_not_the_account() {
        let root = tempfile::tempdir().unwrap();
        let (account, project, worktree) = (
            root.path().join("account"),
            root.path().join("project"),
            root.path().join("worktree"),
        );
        std::fs::create_dir_all(&account).unwrap();
        std::fs::write(account.join("CLAUDE.md"), "account").unwrap();
        start_claude_dir(&project, Some(&account), &[]).unwrap();
        std::fs::write(project.join("CLAUDE.md"), "project").unwrap();

        start_claude_dir(&worktree, Some(&project), &[]).unwrap();
        assert_eq!(
            std::fs::read_to_string(worktree.join("CLAUDE.md")).unwrap(),
            "project"
        );
        std::fs::write(worktree.join("CLAUDE.md"), "worktree").unwrap();
        assert_eq!(
            std::fs::read_to_string(project.join("CLAUDE.md")).unwrap(),
            "project"
        );
    }

    #[test]
    fn copies_who_the_login_is_into_a_project() {
        let root = tempfile::tempdir().unwrap();
        let (login, own) = (root.path().join("login"), root.path().join("own"));
        claude_json(&root.path().join("signed-in"), "a@b.c");
        keep_login_identity(&login, &root.path().join("signed-in")).unwrap();
        std::fs::create_dir_all(&own).unwrap();
        std::fs::write(
            own.join(".claude.json"),
            r#"{"hasCompletedOnboarding":true}"#,
        )
        .unwrap();
        copy_login_identity(&login, &own).unwrap();
        assert_eq!(email(&own), "a@b.c");
        assert_eq!(read_claude_json(&own)["hasCompletedOnboarding"], true);
    }

    #[test]
    fn leaves_scripts_and_restrictions_out_of_the_import() {
        let mut settings: JsonObject = serde_json::from_str(
            r#"{"model":"opus","hooks":{"Stop":[]},"statusLine":{"command":"x"},
            "sandbox":{"allowUnsandboxedCommands":false},
            "permissions":{"defaultMode":"auto","allow":["Bash(ls)"],"deny":["Read(.env)"]}}"#,
        )
        .unwrap();
        for path in NOT_IMPORTED {
            remove_path(&mut settings, path);
        }
        assert_eq!(
            Value::from(settings),
            serde_json::json!({
                "model": "opus",
                "permissions": {"defaultMode": "auto", "allow": ["Bash(ls)"]}
            })
        );
    }

    #[test]
    fn finds_token_between_escape_codes() {
        let out = "\x1b[32m✓ Token created\x1b[0m\r\n\x1b]8;;https://x\x07link\x1b]8;;\x07\r\nsk-ant-oat01-AbC_d-123456789012345678\x1b[0m\r\n";
        assert_eq!(
            find_claude_token(out).as_deref(),
            Some("sk-ant-oat01-AbC_d-123456789012345678")
        );
        assert_eq!(find_claude_token("no token here"), None);
    }

    #[test]
    fn trusts_the_worktree_in_each_agents_config() {
        let wt = Path::new("/Users/me/worki/worktrees/app/fix");
        let claude = trusted_claude_json(r#"{"projects":{"/other":{}},"theme":"dark"}"#, wt)
            .unwrap()
            .unwrap();
        let json: Value = serde_json::from_str(&claude).unwrap();
        assert_eq!(
            json["projects"][wt.to_str().unwrap()]["hasTrustDialogAccepted"],
            true
        );
        assert_eq!(json["theme"], "dark");
        assert_eq!(trusted_claude_json(&claude, wt).unwrap(), None);

        let codex = trusted_codex_config("model = \"o3\"\n", wt)
            .unwrap()
            .unwrap();
        let config: toml::Table = toml::from_str(&codex).unwrap();
        assert_eq!(config["model"].as_str(), Some("o3"));
        assert_eq!(
            config["projects"][wt.to_str().unwrap()]["trust_level"].as_str(),
            Some("trusted")
        );
        assert_eq!(trusted_codex_config(&codex, wt).unwrap(), None);
    }

    #[test]
    fn trusts_a_codex_project_whose_path_has_quotes() {
        for wt in [
            Path::new("/Users/me/say \"hi\"/wt"),
            Path::new("/Users/me/both'and\"q/wt"),
        ] {
            let updated = trusted_codex_config("model = \"o3\"\n", wt)
                .unwrap()
                .unwrap();
            let doc: toml::Table = updated.parse().unwrap();
            assert_eq!(
                doc["projects"][wt.to_str().unwrap()]["trust_level"].as_str(),
                Some("trusted")
            );
            assert_eq!(trusted_codex_config(&updated, wt).unwrap(), None);
        }

        let wt = Path::new("/Users/me/say \"hi\"/wt");
        let escaped = "[projects.\"/Users/me/say \\\"hi\\\"/wt\"]\ntrust_level = \"trusted\"\n";
        assert_eq!(trusted_codex_config(escaped, wt).unwrap(), None);
    }

    #[test]
    fn trusts_a_codex_project_once_even_when_its_config_is_broken() {
        let wt = Path::new("/wt");
        let updated = trusted_codex_config("model = \n", wt).unwrap().unwrap();
        assert!(updated.parse::<toml::Table>().is_err());
        assert_eq!(trusted_codex_config(&updated, wt).unwrap(), None);
    }

    #[test]
    fn trusts_grok_worktrees_and_their_main_checkout() {
        let (repo, wt) = (Path::new("/repo"), Path::new("/wt"));
        let current = "[folders.\"/other\"]\ntrusted = false\n";
        let updated = trusted_grok_folders(current, &[wt, repo]).unwrap().unwrap();
        let doc: toml::Table = updated.parse().unwrap();
        let trusted = |p: &str| doc["folders"][p]["trusted"].as_bool();
        assert_eq!(trusted("/other"), Some(false));
        assert_eq!(trusted("/wt"), Some(true));
        assert_eq!(trusted("/repo"), Some(true));
        assert_eq!(trusted_grok_folders(&updated, &[wt, repo]).unwrap(), None);
    }

    #[test]
    fn reads_who_a_grok_login_is() {
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join("auth.json");
        std::fs::write(
            &file,
            r#"{"grok.com":{"key":"k","email":"me@example.com"}}"#,
        )
        .unwrap();
        let grok = BuiltInAgent::of("grok").unwrap();
        assert_eq!(login_email(grok, &file).as_deref(), Some("me@example.com"));
    }

    #[test]
    fn trusts_worktrees_in_antigravity_settings() {
        let wt = Path::new("/w/feature");
        let settings = trusted_antigravity_workspaces(
            r#"{"theme":"dark","trustedWorkspaces":["/other"]}"#,
            wt,
        )
        .unwrap()
        .unwrap();
        let json: Value = serde_json::from_str(&settings).unwrap();
        assert_eq!(json["theme"], "dark");
        assert_eq!(
            json["trustedWorkspaces"],
            serde_json::json!(["/other", "/w/feature"])
        );
        assert_eq!(trusted_antigravity_workspaces(&settings, wt).unwrap(), None);
        assert!(trusted_antigravity_workspaces("", wt).unwrap().is_some());
    }

    #[test]
    fn links_the_login_file_in_an_agents_folder_to_the_accounts() {
        let tmp = tempfile::tempdir().unwrap();
        let (dir, a, b) = (
            tmp.path().join("codex"),
            tmp.path().join("a"),
            tmp.path().join("b"),
        );
        let link = dir.join("auth.json");
        link_login(&dir, "auth.json", Some(&a)).unwrap();
        assert_eq!(std::fs::read_link(&link).unwrap(), a.join("auth.json"));
        link_login(&dir, "auth.json", Some(&a)).unwrap();
        link_login(&dir, "auth.json", Some(&b)).unwrap();
        assert_eq!(std::fs::read_link(&link).unwrap(), b.join("auth.json"));
        link_login(&dir, "auth.json", None).unwrap();
        assert!(std::fs::symlink_metadata(&link).is_err());
        std::fs::write(&link, "own").unwrap();
        link_login(&dir, "auth.json", None).unwrap();
        assert_eq!(std::fs::read_to_string(&link).unwrap(), "own");
        link_login(&dir, "auth.json", Some(&a)).unwrap();
        assert_eq!(std::fs::read_link(&link).unwrap(), a.join("auth.json"));
    }

    #[test]
    fn mirrors_the_home_folder_but_for_the_agents_own_folder() {
        let tmp = tempfile::tempdir().unwrap();
        let (home, fake, dir) = (
            tmp.path().join("home"),
            tmp.path().join("fake"),
            tmp.path().join("agy"),
        );
        std::fs::create_dir_all(home.join(".gemini/antigravity-cli")).unwrap();
        std::fs::create_dir_all(home.join(".gemini/config")).unwrap();
        std::fs::write(home.join(".gitconfig"), "").unwrap();
        std::fs::write(home.join(".old"), "").unwrap();
        let rel = ".gemini/antigravity-cli";
        mirror_home(&fake, &home, rel, &dir).unwrap();
        std::fs::remove_file(home.join(".old")).unwrap();
        mirror_home(&fake, &home, rel, &dir).unwrap();
        assert_eq!(
            std::fs::read_link(fake.join(".gitconfig")).unwrap(),
            home.join(".gitconfig")
        );
        assert_eq!(
            std::fs::read_link(fake.join(".gemini/config")).unwrap(),
            home.join(".gemini/config")
        );
        assert!(!fake.join(".gemini").is_symlink());
        assert_eq!(std::fs::read_link(fake.join(rel)).unwrap(), dir);
        assert!(std::fs::symlink_metadata(fake.join(".old")).is_err());
    }

    #[test]
    fn starts_the_mac_codex_folder_from_the_home_config_with_a_file_login() {
        let tmp = tempfile::tempdir().unwrap();
        let (home, dir) = (tmp.path().join("home"), tmp.path().join("codex"));
        std::fs::create_dir_all(home.join(".codex")).unwrap();
        std::fs::write(home.join(".codex/config.toml"), "model = \"o4\"\n").unwrap();
        let codex = BuiltInAgent::of("codex").unwrap();
        start_mac_agent_dir(codex, &dir, &home).unwrap();
        start_mac_agent_dir(codex, &dir, &home).unwrap();
        assert_eq!(
            std::fs::read_to_string(dir.join("config.toml")).unwrap(),
            "cli_auth_credentials_store = \"file\"\nmodel = \"o4\"\n"
        );
    }

    #[test]
    fn only_claude_code_signs_in_with_a_token_worki_creates() {
        assert_eq!(claude_sign_in_secret(), Some("CLAUDE_CODE_OAUTH_TOKEN"));
        assert!(is_sign_in_secret("CLAUDE_CODE_OAUTH_TOKEN"));
        assert!(!is_sign_in_secret("OPENAI_API_KEY"));
    }
}
