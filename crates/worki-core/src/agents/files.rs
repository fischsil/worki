//! Files in folders an isolated agent can write. It can put a link in place of any of them, so
//! worki neither reads nor writes through one.

use std::io::{ErrorKind, Read, Write};

use super::*;

/// The text of `dir/name`, or `None` when that isn't a file.
pub(super) fn read(dir: &Path, name: &str) -> Result<Option<String>> {
    let path = dir.join(name);
    match path.symlink_metadata() {
        Ok(meta) if meta.is_file() => {}
        Ok(_) => return Ok(None),
        Err(e) if e.kind() == ErrorKind::NotFound => return Ok(None),
        Err(e) => return Err(e).with_context(|| format!("reading {}", path.display())),
    }
    let mut file = worki_isolation::os::open_no_link(&path)
        .with_context(|| format!("reading {}", path.display()))?;
    if !file.metadata()?.is_file() {
        return Ok(None);
    }
    let mut bytes = Vec::new();
    file.read_to_end(&mut bytes)?;
    Ok(Some(String::from_utf8_lossy(&bytes).into_owned()))
}

/// Puts a new file with `text` at `dir/name`, in place of the file or link there.
pub(super) fn write(dir: &Path, name: &str, text: &str) -> Result<()> {
    std::fs::create_dir_all(dir)?;
    let path = dir.join(name);
    let mut new = tempfile::Builder::new()
        .prefix(".worki-")
        .make_in(dir, |tmp| std::fs::File::create_new(tmp))?;
    new.write_all(text.as_bytes())?;
    if let Some(old) = path.symlink_metadata().ok().filter(|m| m.is_file()) {
        new.as_file().set_permissions(old.permissions())?;
    }
    new.persist(&path)
        .with_context(|| format!("writing {}", path.display()))?;
    Ok(())
}
