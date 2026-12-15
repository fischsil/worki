use std::collections::BTreeMap;

use anyhow::Result;

use super::file;

fn in_keyring() -> bool {
    !file::exists() && keyring::service().is_some()
}

pub fn exists() -> bool {
    file::exists() || keyring::service().is_some_and(|s| keyring::has_item(&s, keyring::ITEM))
}

pub fn key_names() -> Option<Vec<String>> {
    None
}

pub fn read() -> Option<BTreeMap<String, String>> {
    if file::exists() {
        return file::read();
    }
    keyring::read(&keyring::service()?, keyring::ITEM)
}

pub fn write(map: &BTreeMap<String, String>) -> Result<()> {
    let saved = keyring::service()
        .ok_or_else(|| anyhow::anyhow!("no Secret Service"))
        .and_then(|s| keyring::write(&s, keyring::ITEM, map));
    match saved {
        Ok(()) => {
            file::remove();
            Ok(())
        }
        Err(_) => file::write(map),
    }
}

/// Whether secrets are kept in the Secret Service, rather than in [`file`].
pub fn check() -> Option<crate::Check> {
    let ok = in_keyring();
    Some(
        crate::Check::new(
            "vault",
            ok,
            "Secrets are in your keyring",
            "Secrets are in a file only you can read",
        )
        .detail(if ok {
            "worki keeps tokens and passwords in the Secret Service."
        } else {
            "No Secret Service answered (GNOME Keyring, KWallet or KeePassXC), so worki keeps \
             tokens and passwords in a file in its data folder. Start one, and worki moves \
             them there the next time a secret changes."
        }),
    )
}

mod keyring {
    use std::collections::{BTreeMap, HashMap};

    use anyhow::{anyhow, Result};
    use dbus_secret_service::{EncryptionType, Item, SecretService};

    pub const ITEM: (&str, &str) = ("application", "io.fibe.worki");

    /// The Secret Service, waiting at most a minute for the user to unlock it.
    pub fn service() -> Option<SecretService> {
        SecretService::connect_with_max_prompt_timeout(EncryptionType::Dh, 60).ok()
    }

    fn item<'a>(service: &'a SecretService, attribute: (&str, &str)) -> Option<Item<'a>> {
        let found = service.search_items(HashMap::from([attribute])).ok()?;
        found.unlocked.into_iter().chain(found.locked).next()
    }

    pub fn has_item(service: &SecretService, attribute: (&str, &str)) -> bool {
        item(service, attribute).is_some()
    }

    pub fn read(
        service: &SecretService,
        attribute: (&str, &str),
    ) -> Option<BTreeMap<String, String>> {
        let item = item(service, attribute)?;
        item.ensure_unlocked().ok()?;
        serde_json::from_slice(&item.get_secret().ok()?).ok()
    }

    pub fn write(
        service: &SecretService,
        attribute: (&str, &str),
        map: &BTreeMap<String, String>,
    ) -> Result<()> {
        let collection = service
            .get_default_collection()
            .or_else(|_| service.create_collection("Login", "default"))
            .map_err(|e| anyhow!("no default keyring: {e}"))?;
        collection
            .ensure_unlocked()
            .map_err(|e| anyhow!("the keyring stayed locked: {e}"))?;
        collection
            .create_item(
                "worki",
                HashMap::from([attribute]),
                &serde_json::to_vec(map)?,
                true,
                "application/json",
            )
            .map_err(|e| anyhow!("could not save to the keyring: {e}"))?;
        Ok(())
    }

    #[cfg(test)]
    mod tests {
        use super::*;

        #[test]
        #[ignore = "needs a running, unlocked Secret Service"]
        fn keeps_secrets_in_one_keyring_item() {
            let service = service().expect("Secret Service");
            let attribute = ("application", "io.fibe.worki.test");
            let map = BTreeMap::from([("TOKEN".to_owned(), "s3cret".to_owned())]);
            write(&service, attribute, &map).unwrap();
            assert!(has_item(&service, attribute));
            assert_eq!(read(&service, attribute), Some(map));
            item(&service, attribute).unwrap().delete().unwrap();
        }
    }
}
