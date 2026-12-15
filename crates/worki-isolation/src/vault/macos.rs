#[cfg(debug_assertions)]
pub use super::file::{exists, read, write};
#[cfg(not(debug_assertions))]
pub use keychain::{exists, key_names, read, write};

#[cfg(debug_assertions)]
pub fn key_names() -> Option<Vec<String>> {
    None
}

pub fn check() -> Option<crate::Check> {
    None
}

#[cfg(not(debug_assertions))]
mod keychain {
    use std::collections::BTreeMap;

    use anyhow::Result;
    use core_foundation::data::CFData;
    use security_framework::item::{
        ItemAddOptions, ItemAddValue, ItemClass, ItemSearchOptions, ItemUpdateOptions,
        ItemUpdateValue, Limit, SearchResult,
    };
    use security_framework::passwords::get_generic_password;

    const SERVICE: &str = "ch.worki";
    const ACCOUNT: &str = "vault";

    fn search() -> ItemSearchOptions {
        let mut opts = ItemSearchOptions::new();
        opts.class(ItemClass::generic_password())
            .service(SERVICE)
            .account(ACCOUNT)
            .limit(Limit::Max(1));
        opts
    }

    fn attributes() -> Option<std::collections::HashMap<String, String>> {
        let results = search().load_attributes(true).search().ok()?;
        results.into_iter().find_map(|r| match r {
            SearchResult::Dict(_) => r.simplify_dict(),
            _ => None,
        })
    }

    pub fn exists() -> bool {
        attributes().is_some()
    }

    /// Key names from the comment attribute (`icmt`).
    pub fn key_names() -> Option<Vec<String>> {
        Some(
            attributes()
                .and_then(|a| a.get("icmt").cloned())
                .map(|c| {
                    c.lines()
                        .map(str::to_owned)
                        .filter(|l| !l.is_empty())
                        .collect()
                })
                .unwrap_or_default(),
        )
    }

    pub fn read() -> Option<BTreeMap<String, String>> {
        let data = get_generic_password(SERVICE, ACCOUNT).ok()?;
        serde_json::from_slice(&data).ok()
    }

    pub fn write(map: &BTreeMap<String, String>) -> Result<()> {
        let data = serde_json::to_vec(map)?;
        let comment = map.keys().cloned().collect::<Vec<_>>().join("\n");
        if exists() {
            let mut update = ItemUpdateOptions::new();
            update
                .set_value(ItemUpdateValue::Data(CFData::from_buffer(&data)))
                .set_comment(&comment);
            security_framework::item::update_item(&search(), &update)?;
        } else {
            let mut add = ItemAddOptions::new(ItemAddValue::Data {
                class: ItemClass::generic_password(),
                data: CFData::from_buffer(&data),
            });
            add.set_service(SERVICE)
                .set_account_name(ACCOUNT)
                .set_label("worki")
                .set_comment(&comment);
            add.add()?;
        }
        Ok(())
    }
}
