//! The bubblewrap sandbox User Isolation runs agents in on Linux. ACLs alone can't keep the agent
//! from replacing git's pointer files there (renaming a file only needs write access to its
//! folder), so each launch binds them read-only, and hides your home behind a tmpfs with only the
//! repository's `.git`, the worktree and shared installs bound back in.

use std::path::{Path, PathBuf};
use std::process::Command;

use anyhow::{bail, Context, Result};

use super::{admin_dir, worktree_admin_dir, write_private, MacUser};
use crate::protected::{linked_git_files, Protected};
use crate::trace::Traced;
use crate::{Check, Fix, Workspace};

const BWRAP: &str = "/usr/bin/bwrap";
pub(super) const AGENT_SHELL: &str = "/bin/bash";
/// The login profile of [`AGENT_SHELL`].
pub(super) const PROFILE_FILE: &str = ".profile";
const ADMIN_SCRIPT: &str = include_str!("../worki-admin-linux.sh");

/// The `bwrap` command line up to and including `--` for a launch of `user` in `cwd`.
pub(super) fn sandbox(user: &str, cwd: &Path) -> Vec<String> {
    let home = std::env::var_os("HOME").map(PathBuf::from);
    let mut args = vec![BWRAP.to_owned()];
    args.extend(bwrap_args(
        cwd,
        home.as_deref(),
        &read_record(&shared_record(user)),
        &read_record(&folders_record(user)),
        &read_record(&protected_record(user)),
    ));
    args
}

pub(super) fn revoke_legacy_grants(_user: &str, _ws: &Workspace) -> Result<()> {
    Ok(())
}

pub(super) fn remove_account(user: &str, _exists: impl Fn() -> bool) -> Result<()> {
    run_admin(&["remove", user], "")?;
    std::fs::remove_file(shared_record(user)).ok();
    std::fs::remove_file(folders_record(user)).ok();
    std::fs::remove_file(protected_record(user)).ok();
    Ok(())
}

/// Runs the bundled admin script as root through polkit's authentication dialog.
pub(super) fn run_admin(args: &[&str], _prompt: &str) -> Result<()> {
    let script = write_private(&admin_dir()?.join("worki-admin.sh"), ADMIN_SCRIPT)?;
    let out = Command::new("pkexec")
        .arg("/bin/sh")
        .arg(&script)
        .args(args)
        .traced()
        .output()
        .context("pkexec (install polkit to set up User Isolation)")?;
    std::fs::remove_file(&script).ok();
    match out.status.code() {
        Some(0) => Ok(()),
        Some(126) => bail!("Cancelled."),
        _ => bail!("{}", crate::stderr_text(&out)),
    }
}

pub(super) fn checks(backend: &MacUser) -> Vec<Check> {
    let acl = crate::acl::available();
    let sandbox = backend.sudo_ok(&[BWRAP, "--bind", "/", "/", "/bin/true"]);
    vec![
        Check::new(
            "acl",
            acl,
            "setfacl is installed",
            "setfacl is not installed",
        )
        .detail("worki gives the agent user access with POSIX ACLs. Install the acl package."),
        Check::new(
            "sandbox",
            sandbox,
            format!("{} can start bubblewrap", backend.user),
            format!("{} can't start bubblewrap", backend.user),
        )
        .detail(if sandbox {
            "Sessions run with your home hidden and git's pointer files read-only."
        } else {
            "bwrap needs a user namespace. Set up installs an AppArmor profile that allows one \
             where the system restricts them, as Ubuntu does. Install bubblewrap first if it's \
             missing."
        })
        .fix_if_failed(Fix::Provision),
    ]
}

/// The worktree `cwd` is in, its admin folder under `.git/worktrees/` and the repository's
/// `.git`, read from the worktree's `.git` file.
fn linked_worktree_of(cwd: &Path) -> Option<(PathBuf, PathBuf, PathBuf)> {
    let worktree = cwd.ancestors().find(|d| d.join(".git").is_file())?;
    let admin = worktree_admin_dir(worktree).ok()?;
    let git_dir = admin.parent()?.parent()?.to_path_buf();
    Some((worktree.to_path_buf(), admin, git_dir))
}

/// `folders` are the plain-folder projects granted to the agent. A launch in one binds that
/// folder, decided from the record rather than from a `.git` the agent could have planted there.
/// `protected` are the [`Protected`] paths of every worktree granted to the agent.
fn bwrap_args(
    cwd: &Path,
    human_home: Option<&Path>,
    shared: &[PathBuf],
    folders: &[PathBuf],
    protected: &[PathBuf],
) -> Vec<String> {
    let mut args: Vec<String> = ["--die-with-parent", "--dev-bind", "/", "/"]
        .map(String::from)
        .into();
    if let Some(home) = human_home.filter(|h| h.is_dir()) {
        args.extend(["--tmpfs".to_owned(), home.display().to_string()]);
    }
    let mut bind = |kind: &str, path: &Path| {
        args.extend([
            kind.to_owned(),
            path.display().to_string(),
            path.display().to_string(),
        ]);
    };
    let mut read_only = Vec::new();
    let folder = folders
        .iter()
        .find(|f| cwd.starts_with(f) && !human_home.is_some_and(|h| h.starts_with(f)));
    if let Some(folder) = folder {
        bind("--bind", folder);
    } else if let Some((worktree, admin, git_dir)) = linked_worktree_of(cwd) {
        bind("--bind", &git_dir);
        bind("--bind", &worktree);
        read_only.extend(linked_git_files(&worktree, &admin));
        read_only.push(git_dir.join("config"));
        let worktree = worktree.canonicalize().unwrap_or(worktree);
        let here = protected.iter().filter(|p| p.starts_with(&worktree));
        let here = Protected::below(&worktree, here.cloned());
        for dir in here.parents.iter().filter(|d| d.exists()) {
            bind("--bind", dir);
        }
        read_only.extend(here.paths);
    }
    for path in shared {
        bind("--ro-bind-try", path);
    }
    for path in read_only.iter().filter(|p| p.exists()) {
        bind("--ro-bind", path);
    }
    args.extend(["--chdir".into(), cwd.display().to_string(), "--".into()]);
    args
}

fn shared_record(user: &str) -> PathBuf {
    crate::data_dir()
        .join("user-isolation")
        .join(format!("{user}.shared"))
}

/// Plain-folder projects `user` was granted, bound writable into launches in them.
fn folders_record(user: &str) -> PathBuf {
    crate::data_dir()
        .join("user-isolation")
        .join(format!("{user}.folders"))
}

/// The [`Protected`] paths of the worktrees granted to `user`, bound read-only into launches there.
fn protected_record(user: &str) -> PathBuf {
    crate::data_dir()
        .join("user-isolation")
        .join(format!("{user}.protected"))
}

/// Only matters where protection is by entries on the files, which their owner can remove.
pub(super) fn own(_path: &Path) -> Result<()> {
    Ok(())
}

pub(super) fn protect(user: &str, worktree: &Path, protected: &Protected) -> Result<()> {
    let record = protected_record(user);
    let mut all = read_record(&record);
    if all.is_empty() && protected.paths.is_empty() {
        return Ok(());
    }
    all.retain(|p| !p.starts_with(worktree) && p.exists());
    all.extend(protected.paths.iter().cloned());
    write_record(&record, &all)
}

fn read_record(record: &Path) -> Vec<PathBuf> {
    std::fs::read_to_string(record)
        .unwrap_or_default()
        .lines()
        .filter(|l| !l.is_empty())
        .map(PathBuf::from)
        .collect()
}

fn write_record(record: &Path, paths: &[PathBuf]) -> Result<()> {
    std::fs::create_dir_all(record.parent().unwrap_or(Path::new("/")))?;
    let text: String = paths.iter().map(|p| format!("{}\n", p.display())).collect();
    std::fs::write(record, text)?;
    Ok(())
}

fn add_to_record(record: &Path, paths: &[PathBuf]) -> Result<()> {
    let mut all = read_record(record);
    let known = all.len();
    for path in paths {
        if !all.contains(path) {
            all.push(path.clone());
        }
    }
    if all.len() == known {
        return Ok(());
    }
    write_record(record, &all)
}

/// Host paths bound read-only into `user`'s launches: installs shared with "Use my installation".
pub(super) fn shared_install(user: &str, paths: &[PathBuf]) -> Result<()> {
    add_to_record(&shared_record(user), paths)
}

pub(super) fn record_folder(user: &str, folder: &Path) -> Result<()> {
    add_to_record(&folders_record(user), &[folder.to_path_buf()])
}

pub(super) fn forget_folders_in(user: &str, dir: &Path) -> Result<()> {
    let record = folders_record(user);
    let mut all = read_record(&record);
    all.retain(|f| !f.starts_with(dir));
    write_record(&record, &all)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{Backend, LaunchRequest};

    fn git(dir: &Path, args: &[&str]) {
        let ok = Command::new("git")
            .args(args)
            .current_dir(dir)
            .env("GIT_AUTHOR_NAME", "t")
            .env("GIT_AUTHOR_EMAIL", "t@x")
            .env("GIT_COMMITTER_NAME", "t")
            .env("GIT_COMMITTER_EMAIL", "t@x")
            .status()
            .unwrap()
            .success();
        assert!(ok, "git {args:?}");
    }

    #[test]
    fn hides_home_and_binds_pointer_files_read_only() {
        let dir = tempfile::tempdir().unwrap();
        let home = dir.path().canonicalize().unwrap();
        let repo = home.join("repo");
        std::fs::create_dir_all(&repo).unwrap();
        git(&repo, &["init", "-q"]);
        git(&repo, &["commit", "-q", "--allow-empty", "-m", "init"]);
        git(&repo, &["worktree", "add", "-q", "../wt"]);
        let wt = home.join("wt");
        let sub = wt.join("src");
        std::fs::create_dir_all(&sub).unwrap();
        std::fs::create_dir_all(wt.join("tools/hooks")).unwrap();
        std::fs::create_dir_all(home.join("other/hooks")).unwrap();

        let args = bwrap_args(
            &sub,
            Some(&home),
            &[PathBuf::from("/opt/tool")],
            &[],
            &[wt.join("tools/hooks"), home.join("other/hooks")],
        );
        let s = |p: &Path| p.display().to_string();
        let pos = |a: &[&str]| {
            args.windows(a.len())
                .position(|w| w == a)
                .unwrap_or_else(|| panic!("{a:?} in {args:?}"))
        };
        let git_dir = s(&repo.join(".git"));
        let tmpfs = pos(&["--tmpfs", &s(&home)]);
        let bound = pos(&["--bind", &git_dir, &git_dir]);
        let pointer = pos(&["--ro-bind", &s(&wt.join(".git")), &s(&wt.join(".git"))]);
        let commondir = s(&repo.join(".git/worktrees/wt/commondir"));
        let common = pos(&["--ro-bind", &commondir, &commondir]);
        assert!(tmpfs < bound && bound < pointer && bound < common);
        let tools = s(&wt.join("tools"));
        let hooks = s(&wt.join("tools/hooks"));
        assert!(pos(&["--bind", &tools, &tools]) < pos(&["--ro-bind", &hooks, &hooks]));
        assert!(!args.contains(&s(&home.join("other/hooks"))));
        pos(&["--ro-bind-try", "/opt/tool", "/opt/tool"]);
        assert_eq!(
            args[args.len() - 3..],
            ["--chdir".to_owned(), s(&sub), "--".into()]
        );
    }

    #[test]
    fn binds_a_plain_folder_back_into_the_hidden_home() {
        let dir = tempfile::tempdir().unwrap();
        let home = dir.path().canonicalize().unwrap();
        let folder = home.join("notes");
        std::fs::create_dir_all(&folder).unwrap();

        std::fs::create_dir_all(folder.join("x")).unwrap();
        std::fs::write(
            folder.join(".git"),
            format!("gitdir: {}\n", folder.join("x").display()),
        )
        .unwrap();
        let folders = [folder.clone()];

        let args = bwrap_args(&folder.join("x"), Some(&home), &[], &folders, &[]);
        let s = folder.display().to_string();
        let binds: Vec<&[String]> = args.windows(3).filter(|w| w[0] == "--bind").collect();
        assert_eq!(binds, [[String::from("--bind"), s.clone(), s.clone()]]);
        let tmpfs = args.iter().position(|a| a == "--tmpfs").unwrap();
        let bound = args.iter().position(|a| a == "--bind").unwrap();
        assert!(tmpfs < bound);

        let elsewhere = bwrap_args(&home, Some(&home), &[], &folders, &[]);
        assert!(!elsewhere.iter().any(|a| a == "--bind"));
        let around_home = bwrap_args(&home, Some(&home), &[], &[PathBuf::from("/")], &[]);
        assert!(!around_home.iter().any(|a| a == "--bind"));
    }

    #[test]
    fn launches_in_the_sandbox_without_values_in_argv() {
        let req = LaunchRequest {
            cwd: "/w".into(),
            command: Some("exec claude".into()),
            interactive: false,
            stdin: false,
            env: vec![("SECRET_TOKEN".into(), "s3cr3t".into())],
            session: None,
        };
        let l = MacUser::new("_worki_test_no_such_user".into())
            .launch(&req)
            .unwrap();
        assert_eq!(l.program, "/usr/bin/sudo");
        let sandbox = l.args.iter().position(|a| a == BWRAP).unwrap();
        assert_eq!(l.args[sandbox - 1], "--");
        let shell = l.args.iter().position(|a| a == AGENT_SHELL).unwrap();
        assert_eq!(l.args[shell - 1], "--");
        assert!(sandbox < shell);
        assert_eq!(l.args.last().unwrap(), "exec claude");
        assert!(!l.args.iter().any(|a| a.contains("s3cr3t")));
    }
}
