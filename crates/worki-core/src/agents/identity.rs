use super::*;

/// Who a login is, kept beside it in its folder so the two always change together.
pub(super) const IDENTITY: &str = "identity.json";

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

pub(super) fn stored_identity(login: &Path) -> Option<Identity> {
    let text = std::fs::read_to_string(login.join(IDENTITY)).ok()?;
    serde_json::from_str::<Value>(&text)
        .ok()?
        .as_object()
        .filter(|m| !m.is_empty())
        .cloned()
}

pub(super) fn store_identity(login: &Path, identity: &Identity) -> Result<()> {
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
