use super::*;
use crate::protected::{linked_git_files, own_common_dir, worktree_config, Protected};

/// Stable environment name for a worktree: readable part from the folder name, uniqueness from
/// a hash of the full path. Valid for every engine (letters, digits, `-`).
pub fn sandbox_name(worktree: &Path) -> String {
    let base: String = worktree
        .file_name()
        .map(|n| n.to_string_lossy().to_ascii_lowercase())
        .unwrap_or_default()
        .chars()
        .map(|c| if c.is_ascii_alphanumeric() { c } else { '-' })
        .collect();
    let base = base.trim_matches('-');
    let base: String = base.chars().take(30).collect();
    format!(
        "{NAME_PREFIX}{}-{:06x}",
        if base.is_empty() { "worktree" } else { &base },
        crate::fnv1a(Path::new(&container_path(worktree))) & 0xff_ffff
    )
}

/// Where a host path is inside a container: the same path, except on Windows, where `C:\x` is
/// `/c/x` as in Git Bash, so paths in agent output read the same there.
pub(crate) fn container_path(host: &Path) -> String {
    crate::os::shell_path(host)
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) struct Mount {
    pub(super) path: PathBuf,
    pub(super) read_only: bool,
}

impl Mount {
    pub(super) fn writable(path: impl Into<PathBuf>) -> Self {
        Self {
            path: path.into(),
            read_only: false,
        }
    }

    pub(super) fn read_only(path: impl Into<PathBuf>) -> Self {
        Self {
            path: path.into(),
            read_only: true,
        }
    }

    pub(super) fn sbx_arg(&self) -> String {
        format!(
            "{}{}",
            self.path.display(),
            if self.read_only { ":ro" } else { "" }
        )
    }

    pub(super) fn volume_arg(&self) -> String {
        format!(
            "{}:{}{}",
            self.path.display(),
            container_path(&self.path),
            if self.read_only { ":ro" } else { "" }
        )
    }
}

/// Where the project's shared folder is, in environments that have one.
pub(super) const SHARED_FOLDER_ENV: &str = "WORKI_PROJECT_DIR";
/// The CPUs and memory worki asked for when creating the environment.
pub(super) const RESOURCES_ENV: &str = "WORKI_RESOURCES";
/// What the environment keeps read-only beyond what every one does, so that it is replaced when
/// that changes. Raise [`MAIN_CHECKOUT_LAYOUT`] when [`main_checkout_mounts`] protect more.
pub(super) const PROTECTED_ENV: &str = "WORKI_PROTECTED";
const MAIN_CHECKOUT_LAYOUT: &str = "main-checkout-2";

/// Empty when that is nothing, as in environments from before this was recorded.
pub(super) fn protected_mark(ws: &Workspace) -> String {
    let Some(worktree) = ws.worktree.as_deref().filter(|_| !ws.is_folder()) else {
        return String::new();
    };
    let mut parts: Vec<String> = ws
        .protected
        .iter()
        .map(|p| p.path.to_string_lossy().into_owned())
        .collect();
    if crate::same_dir(worktree, &ws.repo) {
        parts.push(MAIN_CHECKOUT_LAYOUT.into());
    }
    if parts.is_empty() {
        return String::new();
    }
    format!("{:x}", crate::fnv1a(Path::new(&parts.join("\n"))))
}

/// `dirs`, made if missing, as writable mounts with the variable that tells each; unset ones
/// left out.
pub(super) fn writable_mounts<'a>(
    dirs: impl IntoIterator<Item = (Option<&'a Path>, &'static str)>,
) -> Result<Vec<(Mount, &'static str)>> {
    let mut out = Vec::new();
    for (dir, var) in dirs {
        let Some(dir) = dir else { continue };
        std::fs::create_dir_all(dir)?;
        let mount = Mount {
            path: dir.to_owned(),
            read_only: false,
        };
        out.push((mount, var));
    }
    Ok(out)
}

/// What of a [`Workspace`] an environment is made with, and replaced when it changes.
#[derive(Debug, PartialEq, Eq)]
pub(super) struct MadeWith {
    pub(super) agent_dirs: BTreeMap<String, PathBuf>,
    pub(super) shared_folder: bool,
    pub(super) resources: Resources,
    pub(super) logins: BTreeMap<String, PathBuf>,
    pub(super) protected: String,
}

impl MadeWith {
    /// In the container's spelling of paths, the one [`Container::made_with`] reads back.
    pub(super) fn of(ws: &Workspace) -> Self {
        let inside = |dirs: &BTreeMap<String, PathBuf>| {
            dirs.iter()
                .map(|(agent, dir)| (agent.clone(), container_path(dir).into()))
                .collect()
        };
        Self {
            agent_dirs: inside(&ws.agent_dirs),
            shared_folder: ws.shared_folder.is_some(),
            resources: ws.resources,
            logins: inside(&ws.logins),
            protected: protected_mark(ws),
        }
    }
}

/// `cpus=4,memory=8`, leaving out unset ones. Environments from before this was recorded read as
/// unset, so they're only replaced once resources are set.
pub(super) fn resources_mark(resources: Resources) -> String {
    let mut parts = Vec::new();
    parts.extend(resources.cpus.map(|c| format!("cpus={c}")));
    parts.extend(resources.memory_gb.map(|m| format!("memory={m}")));
    parts.join(",")
}

pub(super) fn parse_resources_mark(mark: &str) -> Resources {
    let mut resources = Resources::default();
    for part in mark.split(',') {
        match part.trim().split_once('=') {
            Some(("cpus", v)) => resources.cpus = v.parse().ok(),
            Some(("memory", v)) => resources.memory_gb = v.parse().ok(),
            _ => {}
        }
    }
    resources
}

/// A plain folder has no git data to protect: it is mounted writable as it is, and nothing is
/// created in it.
pub(super) fn workspace_mounts(ws: &Workspace, worktree: &Path) -> Result<Vec<Mount>> {
    if ws.is_folder() {
        return Ok(vec![Mount::writable(worktree)]);
    }
    let Protected { parents, paths } = Protected::of(worktree, &ws.protected)?;
    let mut all = mounts(&ws.repo, worktree, admin_dir(worktree).as_deref())?;
    all.extend(parents.into_iter().map(Mount::writable));
    all.extend(paths.into_iter().map(Mount::read_only));
    Ok(all)
}

/// The worktree writable, and of the repository's `.git` only what committing and fetching
/// write: objects, refs, reflogs and the worktree's own admin folder (HEAD, index, FETCH_HEAD).
/// Everything else in `.git` is read-only, above all config files (including
/// submodules' and other worktrees') that your own git would run commands from.
pub(super) fn mounts(repo: &Path, worktree: &Path, admin_dir: Option<&Path>) -> Result<Vec<Mount>> {
    let git = repo.join(".git");
    if crate::same_dir(worktree, repo) {
        return main_checkout_mounts(repo);
    }
    let mut writable = vec![git.join("objects"), git.join("refs"), git.join("logs")];
    writable.extend(admin_dir.map(Path::to_path_buf));
    for dir in &writable {
        std::fs::create_dir_all(dir).ok();
    }
    let pinned = match admin_dir {
        Some(admin) => {
            if admin.is_dir() {
                worktree_config(admin)?;
            }
            linked_git_files(worktree, admin).to_vec()
        }
        None => vec![worktree.join(".git")],
    };
    Ok([Mount::writable(worktree), Mount::read_only(git)]
        .into_iter()
        .chain(writable.into_iter().map(Mount::writable))
        .chain(pinned.into_iter().map(Mount::read_only))
        .filter(|m| m.path.exists())
        .collect())
}

/// In the main checkout git writes HEAD and the index into `.git` itself, so `.git` stays
/// writable; what your own git runs commands from is read-only on top of it: hooks, config, the
/// folders holding submodules' and other worktrees' config, and `commondir`, which makes git read
/// all of that from another folder. They are created first, since an agent could otherwise create
/// one itself, hooks included. `.git` is its own mount so that it can't be renamed.
pub(super) fn main_checkout_mounts(repo: &Path) -> Result<Vec<Mount>> {
    let git = repo.join(".git");
    if git.is_file() {
        return Ok(vec![Mount::writable(repo), Mount::read_only(git)]);
    }
    let mut protected = ["hooks", "info", "modules", "worktrees"]
        .map(|d| git.join(d))
        .to_vec();
    for dir in &protected {
        std::fs::create_dir_all(dir).with_context(|| format!("creating {}", dir.display()))?;
    }
    protected.extend([
        git.join("config"),
        worktree_config(&git)?,
        own_common_dir(&git)?,
    ]);
    Ok([Mount::writable(repo), Mount::writable(git)]
        .into_iter()
        .chain(protected.into_iter().map(Mount::read_only))
        .filter(|m| m.path.exists())
        .collect())
}

pub(super) fn pin_dir(container: &str) -> PathBuf {
    crate::data_dir().join("pins").join(container)
}

/// A read-only file mounted from a copy in a folder of worki's own. Apple's `container` shares a
/// file by sharing its whole folder, and that share replaces a writable mount of the same folder
/// (the worktree, or its admin folder under `.git`). A git pointer holding a path spelled
/// differently inside gets that spelling in its copy.
pub(super) fn pinned_copy(
    container: &str,
    index: usize,
    mount: &Mount,
    rewritten: Option<String>,
) -> Result<String> {
    let dir = pin_dir(container);
    std::fs::create_dir_all(&dir)?;
    let file_name = mount
        .path
        .file_name()
        .map(|n| n.to_string_lossy().into_owned())
        .unwrap_or_default();
    let copy = dir.join(format!("{index}-{file_name}"));
    let copied = match rewritten {
        Some(text) => std::fs::write(&copy, text),
        None => std::fs::copy(&mount.path, &copy).map(drop),
    };
    copied.with_context(|| format!("copying {} for the container", mount.path.display()))?;
    Ok(format!(
        "{}:{}:ro",
        copy.display(),
        container_path(&mount.path)
    ))
}

/// A git pointer's text with its path as the container sees it, when that differs: a worktree's
/// `.git` file holds `gitdir: <path>`, its admin folder's `gitdir` the bare path.
pub(super) fn mapped_pointer(mount: &Mount) -> Option<String> {
    let name = mount.path.file_name()?;
    if name != ".git" && name != "gitdir" {
        return None;
    }
    let text = std::fs::read_to_string(&mount.path).ok()?;
    let line = text.trim_end();
    let (prefix, path) = match crate::gitfile_target(line) {
        Some(path) => ("gitdir: ", path),
        None => ("", line),
    };
    let mapped = format!("{prefix}{}", container_path(Path::new(path)));
    (mapped != line).then(|| mapped + "\n")
}

pub(super) fn admin_dir(worktree: &Path) -> Option<PathBuf> {
    let gitfile = std::fs::read_to_string(worktree.join(".git")).ok()?;
    Some(worktree.join(crate::gitfile_target(&gitfile)?))
}
