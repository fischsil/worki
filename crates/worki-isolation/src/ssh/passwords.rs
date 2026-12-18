use super::*;

/// Passwords by vault key, so the Keychain is read at most once per target and run.
pub(super) static PASSWORDS: Mutex<BTreeMap<String, Option<String>>> = Mutex::new(BTreeMap::new());

pub(super) fn passwords() -> std::sync::MutexGuard<'static, BTreeMap<String, Option<String>>> {
    PASSWORDS.lock().unwrap_or_else(|e| e.into_inner())
}

/// The stored login password for `target`.
pub fn password(target: &SshTarget) -> Option<String> {
    let key = target.vault_key();
    passwords()
        .entry(key.clone())
        .or_insert_with(|| {
            crate::vault::has(&key)
                .then(|| crate::vault::get(&key))
                .flatten()
        })
        .clone()
}

pub fn has_password(target: &SshTarget) -> bool {
    crate::vault::has(&target.vault_key())
}

/// Stores (or with `None` removes) the login password for `target`.
pub fn set_password(target: &SshTarget, password: Option<&str>) -> Result<()> {
    let key = target.vault_key();
    let password = password.filter(|p| !p.is_empty());
    match password {
        Some(p) => crate::vault::set(&key, p)?,
        None => crate::vault::delete(&key)?,
    }
    passwords().insert(key, password.map(str::to_owned));
    Ok(())
}

/// A tiny `SSH_ASKPASS` helper that answers the password prompt from worki's environment.
pub(super) fn askpass_program() -> Result<PathBuf> {
    let path = home_dir().join(".ssh/worki-askpass");
    let body = "#!/bin/sh\nprintf '%s\\n' \"$WORKI_SSH_PASSWORD\"\n";
    if std::fs::read_to_string(&path).ok().as_deref() != Some(body) {
        ssh_dir();
        std::fs::write(&path, body)?;
        crate::os::set_mode(&path, crate::os::Mode::PrivateExecutable)?;
    }
    Ok(path)
}
