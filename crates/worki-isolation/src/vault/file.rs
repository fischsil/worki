use std::collections::BTreeMap;
use std::fs;
use std::io::Write;
use std::os::unix::fs::OpenOptionsExt;
use std::path::{Path, PathBuf};

use anyhow::Result;

fn path() -> PathBuf {
    crate::data_dir().join("dev-secrets.json")
}

#[cfg(target_os = "linux")]
pub fn remove() {
    fs::remove_file(path()).ok();
}

pub fn exists() -> bool {
    path().exists()
}

pub fn read() -> Option<BTreeMap<String, String>> {
    read_from(&path())
}

pub fn write(map: &BTreeMap<String, String>) -> Result<()> {
    write_to(&path(), map)
}

fn read_from(path: &Path) -> Option<BTreeMap<String, String>> {
    serde_json::from_slice(&fs::read(path).ok()?).ok()
}

fn write_to(path: &Path, map: &BTreeMap<String, String>) -> Result<()> {
    if let Some(dir) = path.parent() {
        fs::create_dir_all(dir)?;
    }
    let tmp = path.with_extension("json.tmp");
    let mut file = fs::OpenOptions::new()
        .write(true)
        .create(true)
        .truncate(true)
        .mode(0o600)
        .open(&tmp)?;
    crate::os::set_mode(&tmp, crate::os::Mode::Private)?;
    file.write_all(&serde_json::to_vec(map)?)?;
    file.sync_all()?;
    fs::rename(&tmp, path)?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use std::os::unix::fs::PermissionsExt;

    use super::*;

    #[test]
    fn keeps_secrets_in_a_file_only_the_owner_can_read() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("worki").join("dev-secrets.json");
        let map = BTreeMap::from([("TOKEN".to_owned(), "s3cret".to_owned())]);
        write_to(&path, &map).unwrap();
        assert_eq!(read_from(&path), Some(map));
        let mode = fs::metadata(&path).unwrap().permissions().mode() & 0o777;
        assert_eq!(mode, 0o600);
        assert!(!path.with_extension("json.tmp").exists());
    }
}
