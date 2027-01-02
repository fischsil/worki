use std::path::{Path, PathBuf};

use crate::FilesScope;

/// The folder in [`worki_dir`] that holds the projects' worktrees.
pub const WORKTREES: &str = "worktrees";

pub use worki_isolation::data_dir;

pub fn account_dir(id: &str) -> PathBuf {
    data_dir().join("accounts").join(slug(id))
}

/// What worki keeps for a project outside its repository.
pub fn project_dir(project_id: &str) -> PathBuf {
    data_dir().join("projects").join(slug(project_id))
}

/// The project's own Claude Code files: its settings, `CLAUDE.md` and skills, and with
/// [`crate::AccountSignIn::Token`] everything else Claude Code keeps too.
pub fn project_claude_dir(project_id: &str) -> PathBuf {
    project_agent_dir(project_id, "claude")
}

/// The project's own folder for the agent `executable`, which its worktrees share unless each
/// keeps its own ([`crate::FilesScope`]).
pub fn project_agent_dir(project_id: &str, executable: &str) -> PathBuf {
    project_dir(project_id).join(executable)
}

/// The folder of the agent `executable` for the project's sessions in `worktree`: the project's,
/// or the worktree's as `scope` says. Agents running as you (`as_you`) get another one than those
/// in containers, which could leave commands in its config for them to run.
pub fn agent_dir(
    project_id: &str,
    worktree: Option<&Path>,
    executable: &str,
    scope: FilesScope,
    as_you: bool,
) -> PathBuf {
    let mut dir = match (scope, worktree) {
        (FilesScope::Worktree, Some(worktree)) => worktree_dir(project_id, worktree),
        _ => project_dir(project_id),
    };
    if as_you {
        dir.push("host");
    }
    dir.join(executable)
}

/// The folder all the project's worktrees share ([`crate::ProjectEnvironment::shared_folder`]).
pub fn project_shared_dir(project_id: &str) -> PathBuf {
    project_dir(project_id).join("shared")
}

/// What worki keeps for one of the project's worktrees.
pub fn worktree_dir(project_id: &str, worktree: &Path) -> PathBuf {
    use sha2::{Digest, Sha256};
    let name = worktree
        .file_name()
        .map(|n| slug(&n.to_string_lossy()))
        .unwrap_or_default();
    let hash = Sha256::digest(worktree.to_string_lossy().as_bytes());
    let id: String = hash.iter().take(4).map(|b| format!("{b:02x}")).collect();
    project_dir(project_id)
        .join("worktrees")
        .join(format!("{name}-{id}"))
}

/// The user's experts and workflows (ADR 0024); a debug build keeps its own, like [`data_dir`].
pub fn definitions_dir() -> PathBuf {
    dirs::home_dir()
        .unwrap_or_else(|| PathBuf::from("."))
        .join(if cfg!(debug_assertions) {
            ".worki-dev"
        } else {
            ".worki"
        })
}

/// Where worki creates new projects (ADR 0023), next to the folder of worktrees.
pub fn worki_dir() -> PathBuf {
    dirs::home_dir()
        .unwrap_or_else(|| PathBuf::from("."))
        .join("worki")
}

pub fn default_worktree_root(project_name: &str) -> PathBuf {
    worki_dir().join(WORKTREES).join(slug(project_name))
}

/// Filesystem-friendly form of a branch or project name: `feature/Login Page` → `feature-login-page`.
pub fn slug(name: &str) -> String {
    let mut out = String::with_capacity(name.len());
    for c in name.chars() {
        if c.is_ascii_alphanumeric() || c == '.' || c == '_' {
            out.push(c.to_ascii_lowercase());
        } else if !out.ends_with('-') {
            out.push('-');
        }
    }
    let trimmed = out.trim_matches(|c| c == '-' || c == '.');
    if trimmed.is_empty() {
        "worktree".into()
    } else {
        trimmed.into()
    }
}

/// Branch name for a user-typed worktree name: whitespace runs become `-`, case and `/` are kept.
pub fn branch_name(name: &str) -> String {
    name.split_whitespace().collect::<Vec<_>>().join("-")
}

pub fn worktree_path(root: &Path, branch: &str) -> PathBuf {
    root.join(slug(branch))
}

pub fn expand_tilde(path: &Path) -> PathBuf {
    match path.strip_prefix("~") {
        Ok(rest) => dirs::home_dir()
            .map(|h| h.join(rest))
            .unwrap_or_else(|| path.into()),
        Err(_) => path.into(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn worktree_dirs_are_per_path() {
        let a = worktree_dir("p", Path::new("/w/feat/login"));
        let b = worktree_dir("p", Path::new("/w/feat-login"));
        assert_ne!(a, b);
        assert_eq!(a, worktree_dir("p", Path::new("/w/feat/login")));
        assert!(a.starts_with(project_dir("p").join("worktrees")));
        assert!(a
            .file_name()
            .unwrap()
            .to_string_lossy()
            .starts_with("login-"));
    }

    #[test]
    fn agents_running_as_you_share_no_folder_with_containers() {
        let worktree = Some(Path::new("/w/login"));
        let mut dirs = Vec::new();
        for scope in [FilesScope::Project, FilesScope::Worktree] {
            for as_you in [true, false] {
                dirs.push(agent_dir("p", worktree, "codex", scope, as_you));
            }
        }
        for (i, a) in dirs.iter().enumerate() {
            for (j, b) in dirs.iter().enumerate() {
                assert!(i == j || !a.starts_with(b), "{a:?} is in {b:?}");
            }
        }
        assert_eq!(dirs[1], project_agent_dir("p", "codex"));
    }

    #[test]
    fn slugs() {
        assert_eq!(slug("feature/Login Page"), "feature-login-page");
        assert_eq!(slug("fix//crash__v2"), "fix-crash__v2");
        assert_eq!(slug("/../"), "worktree");
        assert_eq!(slug("release-1.2"), "release-1.2");
    }

    #[test]
    fn branch_names() {
        assert_eq!(branch_name("  Agent Login/v2 "), "Agent-Login/v2");
        assert_eq!(branch_name("fix  the\tbug"), "fix-the-bug");
    }
}
