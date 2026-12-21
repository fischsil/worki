use super::*;

/// Answers the trust question of the agent `executable` for `worktree` in `dir`, the folder it's
/// given in place of the one in its home folder.
pub fn trust_in_agent_dir(
    executable: &str,
    dir: &Path,
    repo: &Path,
    worktree: &Path,
) -> Result<()> {
    let Some(trust) = BuiltInAgent::of(executable).and_then(|a| a.trust.as_ref()) else {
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
pub(super) fn trusted_claude_json(current: &str, worktree: &Path) -> Result<Option<String>> {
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
pub(super) fn trusted_codex_config(current: &str, worktree: &Path) -> Result<Option<String>> {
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
pub(super) fn trusted_antigravity_workspaces(
    current: &str,
    worktree: &Path,
) -> Result<Option<String>> {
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
pub(super) fn trusted_grok_folders(current: &str, folders: &[&Path]) -> Result<Option<String>> {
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
