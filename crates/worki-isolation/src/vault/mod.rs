//! worki's secrets (agent tokens, agent keychain passwords) in a single item of the human's
//! login Keychain.
//!
//! macOS asks for permission when an app reads a Keychain item's *data*. So the data is read at
//! most once per process and cached, while the list of key names lives in the item's comment
//! attribute, which can be read without a prompt. Status checks therefore never prompt.
//!
//! Debug builds keep their secrets in a file only the human can read instead: without an Apple
//! Team ID, macOS ties Keychain access to the binary's hash, so it would ask after every rebuild.
//!
//! Elsewhere the item lives in the desktop's Secret Service (GNOME Keyring, KWallet, KeePassXC).
//! Without one, worki falls back to that file, as `gh` does, and the doctor says so.

use std::collections::BTreeMap;
use std::sync::Mutex;

use anyhow::Result;

static CACHE: Mutex<Option<BTreeMap<String, String>>> = Mutex::new(None);

fn cache() -> std::sync::MutexGuard<'static, Option<BTreeMap<String, String>>> {
    CACHE.lock().unwrap_or_else(|e| e.into_inner())
}

/// Whether `key` has a value. Reads no secret data where the store lists key names separately.
pub fn has(key: &str) -> bool {
    if let Some(map) = cache().as_ref() {
        return map.contains_key(key);
    }
    match platform::key_names() {
        Some(names) => names.iter().any(|k| k == key),
        None => get(key).is_some(),
    }
}

pub fn get(key: &str) -> Option<String> {
    let mut cache = cache();
    if cache.is_none() {
        *cache = Some(if platform::exists() {
            platform::read()?
        } else {
            BTreeMap::new()
        });
    }
    cache.as_ref().and_then(|m| m.get(key).cloned())
}

pub fn set(key: &str, value: &str) -> Result<()> {
    update(|map| {
        map.insert(key.to_owned(), value.to_owned());
    })
}

pub fn delete(key: &str) -> Result<()> {
    if !has(key) {
        return Ok(());
    }
    update(|map| {
        map.remove(key);
    })
}

fn update(change: impl FnOnce(&mut BTreeMap<String, String>)) -> Result<()> {
    let mut cache = cache();
    let mut map = match cache.take() {
        Some(map) => map,
        None if platform::exists() => platform::read()
            .ok_or_else(|| anyhow::anyhow!("could not read worki's stored secrets"))?,
        None => BTreeMap::new(),
    };
    change(&mut map);
    platform::write(&map)?;
    *cache = Some(map);
    Ok(())
}

#[cfg(any(all(target_os = "macos", debug_assertions), target_os = "linux"))]
mod file;
#[cfg_attr(target_os = "macos", path = "macos.rs")]
#[cfg_attr(target_os = "linux", path = "linux.rs")]
#[cfg_attr(windows, path = "windows.rs")]
mod platform;

pub use platform::check;
