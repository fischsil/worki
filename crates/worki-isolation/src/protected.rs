//! Files in a writable checkout that your own git runs commands from: the folder of
//! `core.hooksPath` and the config files yours includes. Agents may read them, not change them.

use std::io::ErrorKind;
use std::path::{Path, PathBuf};

use anyhow::{bail, Context, Result};

#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord)]
pub struct ProtectedPath {
    /// Relative to the worktree, without `.` or `..`.
    pub path: PathBuf,
    pub is_dir: bool,
}

#[derive(Debug, PartialEq, Eq)]
pub(crate) struct Protected {
    /// Folders between the worktree and the paths. Renaming one would move a path away, so an
    /// agent may change what is in them but not the folders themselves.
    pub(crate) parents: Vec<PathBuf>,
    pub(crate) paths: Vec<PathBuf>,
}

impl Protected {
    /// Creates what is missing, since an agent could otherwise create it itself.
    pub(crate) fn of(worktree: &Path, protected: &[ProtectedPath]) -> Result<Self> {
        for path in protected {
            create(worktree, path)?;
        }
        Ok(Self::below(
            worktree,
            protected.iter().map(|p| worktree.join(&p.path)),
        ))
    }

    pub(crate) fn below(worktree: &Path, paths: impl IntoIterator<Item = PathBuf>) -> Self {
        let paths: Vec<PathBuf> = paths.into_iter().collect();
        let mut parents: Vec<PathBuf> = paths
            .iter()
            .flat_map(|p| p.ancestors().skip(1))
            .filter(|dir| dir.starts_with(worktree) && *dir != worktree)
            .map(Path::to_path_buf)
            .collect();
        parents.sort();
        parents.dedup();
        parents.retain(|dir| !paths.iter().any(|p| dir.starts_with(p)));
        Self { parents, paths }
    }
}

/// An agent may have put a link there, which would share or protect a file elsewhere instead.
fn create(worktree: &Path, protected: &ProtectedPath) -> Result<()> {
    let mut at = worktree.to_path_buf();
    let mut parts = protected.path.components().peekable();
    while let Some(part) = parts.next() {
        at.push(part);
        match at.symlink_metadata() {
            Ok(meta) if meta.is_symlink() => bail!(
                "your git runs commands from {}, and {} is a link, so it can't be protected from \
                 the agent. Replace the link with the files themselves, or change core.hooksPath \
                 or include.path in your git config",
                worktree.join(&protected.path).display(),
                at.display()
            ),
            Ok(_) => continue,
            Err(e) if e.kind() == ErrorKind::NotFound => {}
            Err(e) => return Err(e).with_context(|| format!("checking {}", at.display())),
        }
        let created = if parts.peek().is_some() || protected.is_dir {
            std::fs::create_dir(&at)
        } else {
            std::fs::write(&at, "")
        };
        created.with_context(|| format!("creating {}", at.display()))?;
    }
    Ok(())
}

/// The files that tell git where a linked worktree's repository and config are. Rewriting one could
/// point your own git at config the agent controls.
pub(crate) fn linked_git_files(worktree: &Path, admin: &Path) -> [PathBuf; 4] {
    [
        worktree.join(".git"),
        admin.join("gitdir"),
        admin.join("commondir"),
        admin.join("config.worktree"),
    ]
}

/// Makes sure git's per-worktree config in `git_dir` is a file, so that it can be made read-only.
pub(crate) fn worktree_config(git_dir: &Path) -> Result<PathBuf> {
    let path = git_dir.join("config.worktree");
    reset_unless(&path, "", |_| true)?;
    Ok(path)
}

/// Makes `commondir` name the folder it is in, which git treats like having none.
pub(crate) fn own_common_dir(git_dir: &Path) -> Result<PathBuf> {
    let path = git_dir.join("commondir");
    reset_unless(&path, ".\n", |path| {
        std::fs::read_to_string(path).is_ok_and(|text| text.trim_end() == ".")
    })?;
    Ok(path)
}

/// A file that is fine is kept, as it may be mounted right now. Anything else was planted.
fn reset_unless(path: &Path, text: &str, fine: impl Fn(&Path) -> bool) -> Result<()> {
    if path.symlink_metadata().is_ok_and(|m| m.is_file()) && fine(path) {
        return Ok(());
    }
    remove_any(path)
        .and_then(|()| std::fs::write(path, text))
        .with_context(|| format!("creating {}", path.display()))
}

pub(crate) fn remove_any(path: &Path) -> std::io::Result<()> {
    match path.symlink_metadata() {
        Ok(meta) if meta.is_dir() => std::fs::remove_dir_all(path),
        Ok(_) => std::fs::remove_file(path),
        Err(e) if e.kind() == ErrorKind::NotFound => Ok(()),
        Err(e) => Err(e),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn dir(path: &str) -> ProtectedPath {
        ProtectedPath {
            path: path.into(),
            is_dir: true,
        }
    }

    #[test]
    fn creates_missing_paths_and_lists_the_folders_on_the_way() {
        let root = tempfile::tempdir().unwrap();
        create(root.path(), &dir("tools/git/hooks")).unwrap();
        let file = ProtectedPath {
            path: "tools/gitconfig".into(),
            is_dir: false,
        };
        create(root.path(), &file).unwrap();
        create(root.path(), &file).unwrap();
        assert!(root.path().join("tools/git/hooks").is_dir());
        assert!(root.path().join("tools/gitconfig").is_file());

        let paths = ["tools/git/hooks", "tools/gitconfig"].map(|p| root.path().join(p));
        let protected = Protected::below(root.path(), paths.clone());
        assert_eq!(protected.paths, paths);
        assert_eq!(
            protected.parents,
            ["tools", "tools/git"].map(|p| root.path().join(p))
        );
    }

    #[cfg(unix)]
    #[test]
    fn refuses_links() {
        let root = tempfile::tempdir().unwrap();
        let elsewhere = tempfile::tempdir().unwrap();
        std::os::unix::fs::symlink(elsewhere.path(), root.path().join(".husky")).unwrap();
        let err = create(root.path(), &dir(".husky/hooks")).unwrap_err();
        assert!(err.to_string().contains("is a link"), "{err}");
        assert!(!elsewhere.path().join("hooks").exists());
    }

    #[cfg(unix)]
    #[test]
    fn replaces_a_linked_worktree_config_and_keeps_a_real_one() {
        let root = tempfile::tempdir().unwrap();
        let mine = root.path().join("mine");
        std::fs::write(&mine, "secret").unwrap();
        std::os::unix::fs::symlink(&mine, root.path().join("config.worktree")).unwrap();
        let config = worktree_config(root.path()).unwrap();
        assert_eq!(std::fs::read_to_string(&config).unwrap(), "");
        assert_eq!(std::fs::read_to_string(&mine).unwrap(), "secret");
        std::fs::write(&config, "[core]\n").unwrap();
        worktree_config(root.path()).unwrap();
        assert_eq!(std::fs::read_to_string(&config).unwrap(), "[core]\n");
    }
}
