//! No store yet: Credential Manager comes with the Windows port's Phase 1.

use std::collections::BTreeMap;

use anyhow::{bail, Result};

pub fn exists() -> bool {
    false
}

pub fn key_names() -> Option<Vec<String>> {
    Some(Vec::new())
}

pub fn read() -> Option<BTreeMap<String, String>> {
    None
}

pub fn write(_: &BTreeMap<String, String>) -> Result<()> {
    bail!("worki can't store secrets on Windows yet")
}

pub fn check() -> Option<crate::Check> {
    None
}
