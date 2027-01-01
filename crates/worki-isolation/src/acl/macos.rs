//! macOS ACLs (`chmod +a`). Access is granted per path, and everything next to the path is explicitly
//! denied from the first folder others couldn't enter (or, where every folder is open, among
//! your own folders), so granting a path never exposes its siblings.

use crate::trace::Traced;
use std::collections::HashSet;
use std::os::unix::fs::MetadataExt;
use std::path::{Path, PathBuf};
use std::process::Command;

use anyhow::{bail, Context, Result};

use super::{current_uid, route_start, Access, Acl};

/// Full read/write access, inherited by everything created below a directory later.
const FULL_ACCESS: &str =
    "allow list,add_file,search,delete,add_subdirectory,delete_child,readattr,writeattr,\
readextattr,writeextattr,readsecurity,read,write,append,execute,file_inherit,directory_inherit";

/// Read and execute only, inherited the same way.
const READ_ONLY: &str =
    "allow list,search,readattr,readextattr,readsecurity,read,execute,file_inherit,directory_inherit";

/// Read and write for a single file, no inheritance.
const READ_WRITE_FILE: &str =
    "allow read,write,append,readattr,writeattr,readextattr,writeextattr,readsecurity";

/// Lets a path be traversed without listing it.
const ROUTE: &str = "allow search";

/// Marks a routed file the way [`ROUTE`] marks a routed folder.
const FILE_ROUTE: &str = "allow readattr";

/// Keeps a route folder from being listed even when its mode lets everyone read it.
const NO_LIST: &str = "deny list,add_file,add_subdirectory,delete_child";

const DENY: &str =
    "deny list,add_file,search,delete,add_subdirectory,delete_child,readattr,writeattr,\
readextattr,writeextattr,readsecurity,writesecurity,chown,read,write,append,execute";

/// Applied to route folders so entries created there later start out denied. `limit_inherit`
/// stops it at the direct children, so it never reaches into a granted worktree.
const DENY_NEW_ENTRIES: &str = "file_inherit,directory_inherit,only_inherit,limit_inherit";

/// Blocks rewriting a file (git metadata that redirects where git looks for config).
const DENY_MODIFY: &str = "deny write,append,delete,writeattr,writeextattr,writesecurity,chown";

/// [`DENY_MODIFY`] for a folder and everything in it.
const DENY_MODIFY_TREE: &str = "deny write,append,delete,delete_child,writeattr,writeextattr,\
writesecurity,chown,file_inherit,directory_inherit";

const DENY_RENAME: &str = "deny delete";

/// The `chmod +a`/`-a` argument for one entry; with empty `rights`, the prefix of every
/// entry for `user` as `ls -le` prints it.
fn entry(user: &str, rights: &str) -> String {
    format!("user:{user} {rights}")
}

fn chmod(args: &[&str], paths: &[&Path]) -> Result<bool> {
    if paths.is_empty() {
        return Ok(true);
    }
    let status = Command::new("/bin/chmod")
        .args(args)
        .args(paths)
        .stderr(std::process::Stdio::null())
        .traced()
        .status()
        .context("chmod")?;
    Ok(status.success())
}

fn add(path: &Path, user: &str, ace: &str) -> Result<()> {
    if !chmod(&["-h", "+a", &entry(user, ace)], &[path])? {
        bail!("could not change permissions of {}", path.display());
    }
    Ok(())
}

/// The ACL lines of `path` (without the mode line).
fn entries(path: &Path) -> Result<Vec<String>> {
    let out = Command::new("/bin/ls")
        .arg("-led")
        .arg(path)
        .traced()
        .output()
        .context("ls -led")?;
    Ok(String::from_utf8_lossy(&out.stdout)
        .lines()
        .skip(1)
        .map(|l| l.trim().to_owned())
        .collect())
}

fn has(path: &Path, user: &str, pred: impl Fn(&str) -> bool) -> Result<bool> {
    let needle = entry(user, "");
    Ok(entries(path)?
        .iter()
        .any(|l| l.contains(&needle) && pred(l)))
}

/// Whether `user` has an explicit full-access entry on `path`.
fn has_full(path: &Path, user: &str) -> Result<bool> {
    has(path, user, |l| {
        l.contains(" allow ") && l.contains("add_subdirectory") && !l.contains("inherited")
    })
}

/// Which of `paths` give `user` an explicit allow entry, with one `ls` per 200 paths.
fn with_allow(paths: &[PathBuf], user: &str) -> Result<HashSet<PathBuf>> {
    let needle = entry(user, "");
    let mut found = HashSet::new();
    for chunk in paths.chunks(200) {
        let out = Command::new("/bin/ls")
            .arg("-led")
            .args(chunk)
            .traced()
            .output()
            .context("ls -led")?;
        let mut current: Option<&PathBuf> = None;
        for line in String::from_utf8_lossy(&out.stdout).lines() {
            let is_acl = line
                .trim_start()
                .split_once(':')
                .is_some_and(|(n, _)| !n.is_empty() && n.chars().all(|c| c.is_ascii_digit()));
            if !is_acl {
                current = chunk.iter().find(|p| {
                    let p = p.to_string_lossy();
                    line.ends_with(p.as_ref()) || line.contains(&format!(" {p} -> "))
                });
            } else if let Some(path) = current {
                if line.contains(&needle) && line.contains(" allow ") {
                    found.insert(path.clone());
                }
            }
        }
    }
    Ok(found)
}

/// Whether an ACL line grants at least `access`. On directories macOS prints file rights under
/// their directory names (`read` as `list`, `write` as `add_file`, …), so those are skipped.
fn same_rights(line: &str, access: &str) -> bool {
    let (kind, rights) = access.split_once(' ').unwrap_or((access, ""));
    let listed: Vec<&str> = line
        .split_once(&format!(" {kind} "))
        .map(|(_, r)| r.split(',').collect())
        .unwrap_or_default();
    !listed.is_empty()
        && rights
            .split(',')
            .filter(|r| !matches!(*r, "read" | "write" | "append" | "execute"))
            .all(|r| listed.contains(&r))
}

/// Grants `user` `access` on `path` and everything below it. Skipped when the top already has
/// that explicit entry, since `chmod -R` over a large tree is slow.
fn grant_tree(path: &Path, user: &str, access: &str) -> Result<()> {
    if has(path, user, |l| {
        !l.contains("inherited") && same_rights(l, access)
    })? {
        return Ok(());
    }
    if !chmod(&["-R", "+a", &entry(user, access)], &[path])? {
        bail!("could not grant {user} access to {}", path.display());
    }
    Ok(())
}

fn grant_file(path: &Path, user: &str, access: &str) -> Result<()> {
    add(path, user, access)
}

fn deny_modify(path: &Path, user: &str) -> Result<()> {
    add(path, user, DENY_MODIFY)
}

/// Removes every entry for `user` with exactly `access` below `path`, including inherited copies.
fn revoke_tree(path: &Path, user: &str, access: &str) -> Result<()> {
    chmod(&["-R", "-a", &entry(user, access)], &[path])?;
    Ok(())
}

/// Makes each target reachable for `user` and nothing else.
///
/// From the first ancestor that others couldn't enter, every folder on the way gets a
/// traverse-only entry and an inherit-only deny for future entries; every entry next to the
/// route is denied unless it is itself on a route `user` was given earlier (it then carries an
/// allow entry for `user`).
///
/// When every ancestor is open to others (a 755 home, `/Users/Shared`, most external drives),
/// the same starts at the first ancestor you own, else at the target's parent, but only your
/// own folders and entries get entries: other people's can't be changed by you.
fn confine(targets: &[PathBuf], user: &str) -> Result<()> {
    confine_below(targets, user, Path::new("/"))
}

fn confine_below(targets: &[PathBuf], user: &str, floor: &Path) -> Result<()> {
    let uid = current_uid();
    let owned = |p: &Path| std::fs::symlink_metadata(p).is_ok_and(|m| m.uid() == uid);
    let on_route = |p: &Path| targets.iter().any(|t| t.starts_with(p));

    for target in targets {
        let mut chain: Vec<&Path> = target
            .ancestors()
            .skip(1)
            .filter(|a| a.starts_with(floor))
            .collect();
        chain.reverse();
        let Some((start, open)) = route_start(&chain, owned)? else {
            continue;
        };
        let may_change = |p: &Path| !open || owned(p);
        if !open {
            if let Some(dir) = chain[start..].iter().find(|d| !owned(d)) {
                bail!(
                    "{} is private and not owned by you, so it can't be opened for {user}",
                    dir.display()
                );
            }
        }

        // `chmod -a` strips these permissions from every deny entry, so it has to run before
        // the route's own deny entries are added.
        let route: Vec<&Path> = chain[start + 1..]
            .iter()
            .copied()
            .chain([target.as_path()])
            .filter(|p| may_change(p))
            .collect();
        chmod(&["-h", "-a", &entry(user, DENY)], &route)?;
        for dir in chain[start..].iter().filter(|d| may_change(d)) {
            add(dir, user, ROUTE)?;
            add(dir, user, NO_LIST)?;
            add(dir, user, &format!("{DENY},{DENY_NEW_ENTRIES}"))?;
        }
        // The allow entry also marks the target as routed, so later calls for other targets
        // don't deny it as a sibling.
        if may_change(target) {
            let marker = if target.is_dir() { ROUTE } else { FILE_ROUTE };
            add(target, user, marker)?;
        }

        for dir in &chain[start..] {
            let mut siblings = Vec::new();
            for entry in
                std::fs::read_dir(dir).with_context(|| format!("list {}", dir.display()))?
            {
                let path = entry?.path();
                if !on_route(&path) && may_change(&path) {
                    siblings.push(path);
                }
            }
            let routed = with_allow(&siblings, user)?;
            let deny: Vec<&Path> = siblings
                .iter()
                .filter(|p| !routed.contains(*p))
                .map(PathBuf::as_path)
                .collect();
            for chunk in deny.chunks(200) {
                if !chmod(&["-h", "+a", &entry(user, DENY)], chunk)? && open {
                    bail!(
                        "couldn't keep {user} out of the folders next to {} (does this drive support access control lists?)",
                        target.display()
                    );
                }
            }
        }
    }
    Ok(())
}

/// Every entry kind worki adds, for removal. `chmod -a` needs the exact text.
fn all_entry_kinds() -> Vec<String> {
    vec![
        FULL_ACCESS.into(),
        READ_ONLY.into(),
        READ_WRITE_FILE.into(),
        ROUTE.into(),
        NO_LIST.into(),
        FILE_ROUTE.into(),
        DENY.into(),
        format!("{DENY},{DENY_NEW_ENTRIES}"),
        DENY_MODIFY.into(),
        DENY_MODIFY_TREE.into(),
        DENY_RENAME.into(),
    ]
}

/// Removes all of worki's entries for `user` from `path` and, if `recursive`, below it.
fn purge(path: &Path, user: &str, recursive: bool) -> Result<()> {
    let flags = if recursive { "-R" } else { "-h" };
    for kind in all_entry_kinds() {
        chmod(&[flags, "-a", &entry(user, &kind)], &[path])?;
    }
    Ok(())
}

/// Follows the traverse-only routes from `dir` and removes every entry for `user` on them, on
/// the entries next to them, and inside granted trees.
fn purge_routes(dir: &Path, user: &str) -> Result<()> {
    if !has(dir, user, |_| true)? {
        return Ok(());
    }
    let needle = entry(user, "");
    if let Ok(children) = std::fs::read_dir(dir) {
        for child in children.flatten().map(|e| e.path()) {
            let lines = entries(&child)?;
            let mine: Vec<&String> = lines.iter().filter(|l| l.contains(&needle)).collect();
            if mine.is_empty() {
                continue;
            }
            let routed = mine
                .iter()
                .any(|l| same_rights(l, ROUTE) && !l.contains("add_file"));
            let granted = mine
                .iter()
                .any(|l| same_rights(l, READ_ONLY) || same_rights(l, FULL_ACCESS));
            let real_dir = child.is_dir() && !child.is_symlink();
            if real_dir && routed && !granted {
                purge_routes(&child, user)?;
            } else {
                purge(&child, user, real_dir && granted)?;
            }
        }
    }
    purge(dir, user, false)
}

pub struct PlatformAcl;

fn rights(access: Access) -> &'static str {
    match access {
        Access::Full => FULL_ACCESS,
        Access::ReadOnly => READ_ONLY,
        Access::ReadWriteFile => READ_WRITE_FILE,
    }
}

impl PlatformAcl {
    /// Whether `user` has an explicit full-access entry on `path`.
    pub fn has_full(&self, path: &Path, user: &str) -> Result<bool> {
        has_full(path, user)
    }

    /// Removes the `access` entries [`Acl::grant_tree`] added below `path`.
    pub fn revoke_tree(&self, path: &Path, user: &str, access: Access) -> Result<()> {
        revoke_tree(path, user, rights(access))
    }

    pub fn deny_modify_tree(&self, path: &Path, user: &str) -> Result<()> {
        if !chmod(&["-R", "+a", &entry(user, DENY_MODIFY_TREE)], &[path])? {
            bail!("could not protect {} from {user}", path.display());
        }
        Ok(())
    }

    /// Keeps `user` from deleting or renaming the folder `path`, not from changing what's in it.
    pub fn deny_rename(&self, path: &Path, user: &str) -> Result<()> {
        add(path, user, DENY_RENAME)
    }
}

impl Acl for PlatformAcl {
    fn grant_tree(&self, path: &Path, users: &[&str], access: Access) -> Result<()> {
        users
            .iter()
            .try_for_each(|user| grant_tree(path, user, rights(access)))
    }
    fn grant_file(&self, path: &Path, user: &str, access: Access) -> Result<()> {
        grant_file(path, user, rights(access))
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
    use std::os::unix::fs::PermissionsExt;

    use super::*;

    fn lines(path: &Path) -> Vec<String> {
        entries(path).unwrap()
    }

    #[test]
    fn matches_rights_as_printed_for_directories() {
        let line = "0: user:x allow list,add_file,search,delete,add_subdirectory,delete_child,readattr,writeattr,readextattr,writeextattr,readsecurity,file_inherit,directory_inherit";
        assert!(same_rights(line, FULL_ACCESS));
        assert!(same_rights(line, READ_ONLY));
        assert!(!same_rights("0: user:x allow search", FULL_ACCESS));
        assert!(!same_rights(line, "deny search"));
    }

    #[test]
    fn grants_and_revokes_inheritable_access() {
        let me = crate::current_user();
        let dir = tempfile::tempdir().unwrap();
        std::fs::create_dir(dir.path().join("sub")).unwrap();
        std::fs::write(dir.path().join("sub/f"), "x").unwrap();

        grant_tree(dir.path(), &me, READ_ONLY).unwrap();
        let allowed = |p: &str| {
            let path = dir.path().join(p);
            with_allow(std::slice::from_ref(&path), &me)
                .unwrap()
                .contains(&path)
        };
        assert!(allowed("sub/f"));
        assert!(!has_full(dir.path(), &me).unwrap());

        grant_tree(dir.path(), &me, FULL_ACCESS).unwrap();
        assert!(has_full(dir.path(), &me).unwrap());
        std::fs::write(dir.path().join("sub/new"), "y").unwrap();
        assert!(allowed("sub/new"));

        let before = lines(dir.path());
        grant_tree(dir.path(), &me, FULL_ACCESS).unwrap();
        assert_eq!(lines(dir.path()), before, "granting again changes nothing");

        revoke_tree(dir.path(), &me, FULL_ACCESS).unwrap();
        assert!(!has_full(dir.path(), &me).unwrap());
        assert!(!lines(&dir.path().join("sub/new"))
            .iter()
            .any(|l| l.contains("add_subdirectory")));
    }

    #[test]
    fn shares_one_file_of_a_folder() {
        let root = tempfile::tempdir().unwrap();
        let bin = root.path().join("bin");
        std::fs::create_dir(&bin).unwrap();
        for name in ["agy", "other"] {
            std::fs::write(bin.join(name), "x").unwrap();
        }
        let agy = bin.join("agy");

        confine_below(std::slice::from_ref(&agy), "nobody", root.path()).unwrap();
        grant_tree(&agy, "nobody", READ_ONLY).unwrap();

        let any = |p: &Path, text: &str| lines(p).iter().any(|l| l.contains(text));
        assert!(any(&agy, "user:nobody allow read,execute"));
        assert!(!any(&agy, "deny"));
        assert!(any(&bin.join("other"), "user:nobody deny read"));
        assert!(any(&bin, "user:nobody deny list"));

        purge_routes(root.path(), "nobody").unwrap();
        for p in [&agy, &bin.join("other"), &bin] {
            assert!(!any(p, "user:nobody"), "{:?}", lines(p));
        }
    }

    /// A repository in folders everyone can enter (a 755 home, `/Users/Shared`): the folders
    /// next to it are still denied.
    #[test]
    fn confines_targets_in_open_folders() {
        let root = tempfile::tempdir().unwrap();
        for dir in [root.path().to_path_buf(), root.path().join("shared")] {
            std::fs::create_dir_all(&dir).unwrap();
            std::fs::set_permissions(&dir, std::fs::Permissions::from_mode(0o755)).unwrap();
        }
        let shared = root.path().join("shared");
        for d in [
            "app/.git",
            "other-repo",
            "worktrees/app/a",
            "worktrees/app/b",
        ] {
            std::fs::create_dir_all(shared.join(d)).unwrap();
        }
        std::fs::write(shared.join("notes.txt"), "secret").unwrap();

        let targets = [shared.join("app/.git"), shared.join("worktrees/app/a")];
        confine_below(&targets, "nobody", root.path()).unwrap();

        let denied = |p: &str| {
            lines(&shared.join(p)).iter().any(|l| {
                l.contains("user:nobody deny")
                    && !l.contains("deny list,add_file,add_subdirectory,delete_child")
                    && !l.contains("only_inherit")
            })
        };
        for p in ["notes.txt", "other-repo", "worktrees/app/b"] {
            assert!(denied(p), "{p} should be denied");
        }
        for p in ["app", "app/.git", "worktrees", "worktrees/app/a"] {
            assert!(!denied(p), "{p} should not be denied");
        }
        purge_routes(root.path(), "nobody").unwrap();
    }

    /// Uses `nobody` as the subject so the test user keeps its own access.
    #[test]
    fn confines_to_targets() {
        let root = tempfile::tempdir().unwrap();
        std::fs::set_permissions(root.path(), std::fs::Permissions::from_mode(0o755)).unwrap();
        let home = root.path().join("home");
        std::fs::create_dir(&home).unwrap();
        std::fs::set_permissions(&home, std::fs::Permissions::from_mode(0o750)).unwrap();
        for d in [
            "git/app/.git",
            "git/other",
            "worktrees/app/a",
            "worktrees/app/b",
        ] {
            std::fs::create_dir_all(home.join(d)).unwrap();
        }
        std::fs::write(home.join(".npmrc"), "token").unwrap();

        let targets = [home.join("git/app/.git"), home.join("worktrees/app/a")];
        confine_below(&targets, "nobody", root.path()).unwrap();

        let denied = |p: &str| {
            lines(&home.join(p)).iter().any(|l| {
                l.contains("user:nobody deny")
                    && !l.contains("deny list,add_file,add_subdirectory,delete_child")
                    && !l.contains("only_inherit")
            })
        };
        let unlistable = |p: &str| {
            lines(&home.join(p))
                .iter()
                .any(|l| l.contains("user:nobody deny list,add_file,add_subdirectory,delete_child"))
        };
        let routed = |p: &str| {
            lines(&home.join(p))
                .iter()
                .any(|l| l.contains("user:nobody allow search"))
        };
        assert!(routed("") && routed("git") && routed("git/app") && routed("worktrees/app"));
        assert!(
            unlistable("git")
                && unlistable("git/app")
                && unlistable("worktrees")
                && unlistable("worktrees/app")
        );
        for p in [
            ".npmrc",
            "git/other",
            "worktrees/app/b",
            "git/app/.git/../../other",
        ] {
            assert!(denied(p), "{p} should be denied");
        }
        for p in ["git", "git/app/.git", "worktrees/app/a"] {
            assert!(!denied(p), "{p} should not be denied");
        }

        std::fs::create_dir(home.join("new-folder")).unwrap();
        assert!(
            lines(&home.join("new-folder"))
                .iter()
                .any(|l| l.contains("user:nobody inherited deny")),
            "new entries inherit the deny"
        );

        confine_below(&[home.join("worktrees/app/b")], "nobody", root.path()).unwrap();
        assert!(!denied("worktrees/app/b"));
        assert!(!denied("worktrees/app/a"), "earlier routes stay open");

        grant_tree(&home.join("git/app/.git"), "nobody", READ_ONLY).unwrap();
        std::fs::write(home.join("git/app/.git/HEAD"), "ref").unwrap();
        purge_routes(&home, "nobody").unwrap();
        for p in [
            "",
            ".npmrc",
            "git",
            "git/other",
            "git/app",
            "git/app/.git",
            "git/app/.git/HEAD",
            "worktrees/app/a",
            "new-folder",
        ] {
            assert!(
                !lines(&home.join(p))
                    .iter()
                    .any(|l| l.contains("user:nobody")),
                "{p} still has entries: {:?}",
                lines(&home.join(p))
            );
        }
    }
}
