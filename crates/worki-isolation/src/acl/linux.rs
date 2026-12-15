//! POSIX ACLs (`setfacl`) for User Isolation on Linux. The agent's
//! launches run in bubblewrap with your home behind a tmpfs, so only the paths bound back in are
//! visible; these entries give the agent the access it needs on them and a traverse-only route
//! to their real location. POSIX ACLs have no deny entries: a named entry with fewer rights
//! (`--x`) wins over the mode's "other" bits instead.

use crate::trace::Traced;
use std::os::unix::fs::MetadataExt;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

use anyhow::{bail, Context, Result};

use super::{current_uid, route_start, Access, Acl};

const FULL_ACCESS: &str = "rwX";
const READ_ONLY: &str = "rX";
const READ_WRITE_FILE: &str = "rw";
const ROUTE: &str = "x";

fn setfacl(args: &[&str], path: &Path) -> Result<bool> {
    let status = Command::new("setfacl")
        .args(args)
        .arg(path)
        .stderr(Stdio::null())
        .traced()
        .status()
        .context("setfacl (install the acl package)")?;
    Ok(status.success())
}

/// `-R -P` when `recursive`: walks the tree without following symlinks.
fn walk(recursive: bool) -> &'static [&'static str] {
    if recursive {
        &["-R", "-P"]
    } else {
        &[]
    }
}

fn modify(path: &Path, spec: &str, recursive: bool) -> Result<()> {
    if !setfacl(&[walk(recursive), &["-m", spec]].concat(), path)? {
        bail!(
            "could not change permissions of {} (does its filesystem support ACLs?)",
            path.display()
        );
    }
    Ok(())
}

/// The ACL of `path` as `getfacl` prints it, without comments.
fn entries(path: &Path) -> Result<Vec<String>> {
    let out = Command::new("getfacl")
        .args(["-p", "-c", "-n"])
        .arg(path)
        .stderr(Stdio::null())
        .traced()
        .output()
        .context("getfacl (install the acl package)")?;
    Ok(String::from_utf8_lossy(&out.stdout)
        .lines()
        .map(str::to_owned)
        .collect())
}

fn uid_of(user: &str) -> Option<String> {
    super::uid_of(Some(user)).map(|uid| uid.to_string())
}

/// The rights of the user with `uid`'s access entry on `path`, as `rwx` with dashes.
fn rights_of(path: &Path, uid: &str) -> Result<Option<String>> {
    let prefix = format!("user:{uid}:");
    Ok(entries(path)?
        .iter()
        .find_map(|l| l.strip_prefix(&prefix))
        .map(|r| r.split_whitespace().next().unwrap_or_default().to_owned()))
}

/// Grants `users` `access` on `path` and everything below it, and on what is created there
/// later, in one walk: `setfacl -R` puts default entries on folders only. Symlinks are not
/// followed.
fn grant_tree(path: &Path, users: &[&str], access: &str) -> Result<()> {
    let dir = path.is_dir();
    let spec: Vec<String> = users
        .iter()
        .flat_map(|user| {
            let default = dir.then(|| format!("d:u:{user}:{access}"));
            std::iter::once(format!("u:{user}:{access}")).chain(default)
        })
        .collect();
    modify(path, &spec.join(","), true)
}

fn grant_file(path: &Path, user: &str, access: &str) -> Result<()> {
    modify(path, &format!("u:{user}:{access}"), false)
}

/// Read-only for `user`. On Linux this can't stop the file being replaced, since that only
/// needs write access to its folder: the launch binds such files read-only instead.
fn deny_modify(path: &Path, user: &str) -> Result<()> {
    modify(path, &format!("u:{user}:r"), false)
}

/// Gives `user` a traverse-only entry on every folder of yours on the way to each target, from
/// the first one others can't enter (else the first one you own), so the sandbox can bind the
/// targets in and [`purge_routes`] can follow the way back. A named entry wins over the mode's
/// "other" bits, so these folders can't be listed either. Folders not yours that others can't
/// enter are refused: their owner would have to open them.
fn confine(targets: &[PathBuf], user: &str) -> Result<()> {
    let uid = current_uid();
    let owned = |p: &Path| std::fs::symlink_metadata(p).is_ok_and(|m| m.uid() == uid);
    let Some(agent) = uid_of(user) else {
        bail!("no user {user}");
    };
    for target in targets {
        let mut chain: Vec<&Path> = target.ancestors().skip(1).collect();
        chain.reverse();
        let Some((index, _)) = route_start(&chain, owned)? else {
            continue;
        };
        for dir in &chain[index..] {
            if !owned(dir) {
                if super::others_can_enter(dir)? {
                    continue;
                }
                bail!(
                    "{} is private and not owned by you, so it can't be opened for {user}",
                    dir.display()
                );
            }
            if rights_of(dir, &agent)?.is_none() {
                modify(dir, &format!("u:{user}:{ROUTE}"), false)?;
            }
        }
    }
    Ok(())
}

/// Removes `user`'s entries, access and default, from `path` and, if `recursive`, below it.
fn purge(path: &Path, user: &str, recursive: bool) -> Result<()> {
    let spec = format!("u:{user},d:u:{user}");
    setfacl(&[walk(recursive), &["-x", &spec]].concat(), path)?;
    Ok(())
}

/// Follows the traverse-only routes from `dir` and removes every entry for `user` on them and
/// inside the trees they lead to.
fn purge_routes(dir: &Path, user: &str) -> Result<()> {
    match uid_of(user) {
        Some(uid) => purge_routes_of(dir, user, &uid),
        None => Ok(()),
    }
}

fn purge_routes_of(dir: &Path, user: &str, uid: &str) -> Result<()> {
    if rights_of(dir, uid)?.is_none() {
        return Ok(());
    }
    if let Ok(children) = std::fs::read_dir(dir) {
        for child in children.flatten().map(|e| e.path()) {
            if child.is_symlink() {
                continue;
            }
            match rights_of(&child, uid)? {
                Some(r) if r == "--x" && child.is_dir() => purge_routes_of(&child, user, uid)?,
                Some(_) => purge(&child, user, child.is_dir())?,
                None => {}
            }
        }
    }
    purge(dir, user, false)
}

/// Whether `setfacl` is installed.
pub fn available() -> bool {
    Command::new("setfacl")
        .arg("--version")
        .output()
        .is_ok_and(|o| o.status.success())
}

pub struct PlatformAcl;

fn spec(access: Access) -> &'static str {
    match access {
        Access::Full => FULL_ACCESS,
        Access::ReadOnly => READ_ONLY,
        Access::ReadWriteFile => READ_WRITE_FILE,
    }
}

impl Acl for PlatformAcl {
    fn grant_tree(&self, path: &Path, users: &[&str], access: Access) -> Result<()> {
        grant_tree(path, users, spec(access))
    }
    fn grant_file(&self, path: &Path, user: &str, access: Access) -> Result<()> {
        grant_file(path, user, spec(access))
    }
    fn deny_modify(&self, path: &Path, user: &str) -> Result<()> {
        deny_modify(path, user)
    }
    fn confine(&self, targets: &[PathBuf], user: &str) -> Result<()> {
        confine(targets, user)
    }
    fn purge(&self, path: &Path, user: &str, recursive: bool) -> Result<()> {
        purge(path, user, recursive)
    }
    fn purge_routes(&self, dir: &Path, user: &str) -> Result<()> {
        purge_routes(dir, user)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn rights(path: &Path, user: &str) -> Result<Option<String>> {
        rights_of(path, &uid_of(user).unwrap())
    }

    #[test]
    fn grants_routes_and_purges_them() {
        if !available() {
            return;
        }
        let me = crate::current_user();
        let dir = tempfile::tempdir().unwrap();
        let private = dir.path().join("private");
        let target = private.join("repo/.git");
        std::fs::create_dir_all(target.join("objects")).unwrap();
        std::fs::set_permissions(
            &private,
            <std::fs::Permissions as std::os::unix::fs::PermissionsExt>::from_mode(0o700),
        )
        .unwrap();
        if !setfacl(&["-m", &format!("u:{me}:rwx")], &private).unwrap() {
            return;
        }
        purge(&private, &me, false).unwrap();

        confine(std::slice::from_ref(&target), &me).unwrap();
        assert_eq!(rights(&private, &me).unwrap().as_deref(), Some("--x"));
        grant_tree(&target, &[&me], FULL_ACCESS).unwrap();
        assert_eq!(
            rights(&target.join("objects"), &me).unwrap().as_deref(),
            Some("rwx")
        );
        assert!(entries(&target)
            .unwrap()
            .iter()
            .any(|l| l.starts_with("default:user:")));

        purge_routes(&private, &me).unwrap();
        assert_eq!(rights(&private, &me).unwrap(), None);
        assert_eq!(rights(&target.join("objects"), &me).unwrap(), None);
    }
}
