//! Access control lists for User Isolation: what the agent user may reach of your files. One
//! interface, implemented with macOS ACLs (`chmod +a`) and with POSIX ACLs (`setfacl`) on Linux.

use std::os::unix::fs::MetadataExt;
use std::path::{Path, PathBuf};
use std::process::Command;

use anyhow::{Context, Result};

use crate::trace::Traced;

#[cfg(not(target_os = "macos"))]
mod linux;
#[cfg(target_os = "macos")]
mod macos;

#[cfg(not(target_os = "macos"))]
pub use linux::{available, LinuxAcl as PlatformAcl};
#[cfg(target_os = "macos")]
pub use macos::MacAcl as PlatformAcl;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Access {
    /// Read and write, inherited by what is created below a folder later.
    Full,
    /// Read and execute, inherited the same way.
    ReadOnly,
    /// Read and write for one file.
    ReadWriteFile,
}

pub trait Acl {
    /// Grants `users` `access` on `path`, everything below it and what is created there later.
    fn grant_tree(&self, path: &Path, users: &[&str], access: Access) -> Result<()>;
    fn grant_file(&self, path: &Path, user: &str, access: Access) -> Result<()>;
    /// Keeps `user` from rewriting `path`, as far as the platform's ACLs can.
    fn deny_modify(&self, path: &Path, user: &str) -> Result<()>;
    /// Makes each target reachable for `user` without exposing what is next to it.
    fn confine(&self, targets: &[PathBuf], user: &str) -> Result<()>;
    /// Removes all of worki's entries for `user` from `path` and, if `recursive`, below it.
    fn purge(&self, path: &Path, user: &str, recursive: bool) -> Result<()>;
    /// Follows the routes [`Acl::confine`] made from `dir` and removes `user`'s entries on
    /// them and in the trees they lead to.
    fn purge_routes(&self, dir: &Path, user: &str) -> Result<()>;
}

pub const ACL: PlatformAcl = PlatformAcl;

fn others_can_enter(path: &Path) -> Result<bool> {
    Ok(std::fs::metadata(path)
        .with_context(|| format!("stat {}", path.display()))?
        .mode()
        & 0o001
        != 0)
}

/// The uid of `user`, or yours without one.
fn uid_of(user: Option<&str>) -> Option<u32> {
    Command::new("/usr/bin/id")
        .arg("-u")
        .args(user)
        .traced()
        .output()
        .ok()
        .filter(|o| o.status.success())
        .and_then(|o| String::from_utf8_lossy(&o.stdout).trim().parse().ok())
}

fn current_uid() -> u32 {
    uid_of(None).unwrap_or(u32::MAX)
}

/// Where a target's route starts in `chain` (its ancestors from the top), and whether the folders
/// there are open to others.
fn route_start(chain: &[&Path], owned: impl Fn(&Path) -> bool) -> Result<Option<(usize, bool)>> {
    if chain.is_empty() {
        return Ok(None);
    }
    for (index, dir) in chain.iter().enumerate() {
        if !others_can_enter(dir)? {
            return Ok(Some((index, false)));
        }
    }
    let index = chain
        .iter()
        .position(|d| owned(d))
        .unwrap_or(chain.len() - 1);
    Ok(Some((index, true)))
}
