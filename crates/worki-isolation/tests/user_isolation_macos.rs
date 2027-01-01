#![cfg(target_os = "macos")]

mod common;

use std::path::PathBuf;
use std::process::Command;

use common::{as_agent, git};
use worki_isolation::{Isolation, ProtectedPath, Workspace};

#[test]
#[ignore = "needs the agent user _worki set up"]
fn agent_commits_but_cant_change_what_your_git_runs() {
    let root = tempfile::Builder::new()
        .prefix("worki-ui-")
        .tempdir_in("/private/tmp")
        .unwrap();
    let repo = root.path().join("repo");
    let wt = root.path().join("wt");
    std::fs::create_dir_all(&repo).unwrap();
    git(&repo, &["init", "-q", "-b", "main"]);
    git(&repo, &["commit", "-q", "--allow-empty", "-m", "init"]);
    git(&repo, &["worktree", "add", "-q", "-b", "task", "../wt"]);
    let config = repo.join(".git/worktrees/wt/config.worktree");

    let backend = Isolation::MacUser {
        user: "_worki".into(),
    }
    .backend();
    backend.ready().expect("agent user set up");
    let mut ws = Workspace {
        repo: repo.clone(),
        kind: worki_isolation::ProjectKind::Git,
        worktree_root: root.path().to_owned(),
        worktree: Some(wt.clone()),
        agent_dirs: Default::default(),
        logins: Default::default(),
        shared_folder: None,
        resources: Default::default(),
        protected: Vec::new(),
        outdated: Default::default(),
    };
    backend.grant_access(&ws).unwrap();

    let (ok, out) = as_agent(
        &*backend,
        &wt,
        "mkdir -p tools/hooks && echo old > tools/hooks/pre-commit && chmod 700 tools/hooks/pre-commit",
    );
    assert!(ok, "the agent owns the hooks from before: {out}");

    ws.protected = [("tools/hooks", true), ("gitconfig", false)]
        .map(|(path, is_dir)| ProtectedPath {
            path: PathBuf::from(path),
            is_dir,
        })
        .to_vec();
    backend.grant_access(&ws).unwrap();
    backend.grant_access(&ws).expect("granting again");

    let config = config.display();
    for attack in [
        "echo x > tools/hooks/pre-commit".to_owned(),
        "echo x > tools/hooks/pre-push".to_owned(),
        "chmod -N tools/hooks/pre-commit".to_owned(),
        "chmod -R -N tools/hooks".to_owned(),
        "chmod -N tools".to_owned(),
        "rm -f tools/hooks/pre-commit".to_owned(),
        "mv tools/hooks tools/moved".to_owned(),
        "mv tools moved".to_owned(),
        "echo x > gitconfig".to_owned(),
        "echo x > planted && mv -f planted gitconfig".to_owned(),
        format!("echo x > {config}"),
        format!("rm -f {config}"),
        format!("echo x > planted && mv -f planted {config}"),
    ] {
        let (ok, out) = as_agent(&*backend, &wt, &attack);
        assert!(!ok, "`{attack}` must fail: {out}");
    }
    let hook = wt.join("tools/hooks/pre-commit");
    assert_eq!(std::fs::read_to_string(&hook).unwrap(), "old\n");

    let (ok, out) = as_agent(
        &*backend,
        &wt,
        "echo x > tools/mine && git add tools/mine && git -c user.name=a -c user.email=a@x commit --no-verify -qm agent",
    );
    assert!(ok, "the rest stays writable: {out}");
    std::fs::write(&hook, "yours").expect("you can still change your hooks");

    backend.forget_project(&ws).unwrap();
    for path in [
        "tools",
        "tools/hooks",
        "tools/hooks/pre-commit",
        "gitconfig",
    ] {
        let acl = Command::new("ls")
            .arg("-led")
            .arg(wt.join(path))
            .output()
            .unwrap();
        let acl = String::from_utf8_lossy(&acl.stdout).into_owned();
        assert!(!acl.contains("user:_worki "), "entries left: {acl}");
    }
}
