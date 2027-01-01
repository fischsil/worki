#![cfg(target_os = "linux")]

mod common;

use std::path::PathBuf;
use std::process::Command;

use common::{as_agent, git};
use worki_isolation::{Isolation, ProtectedPath, Workspace};

#[test]
#[ignore = "needs the agent user _worki set up with worki-admin-linux.sh, sudo, setfacl and bwrap"]
fn agent_commits_but_cant_reach_home_or_pointer_files() {
    let home = PathBuf::from(std::env::var("HOME").unwrap());
    std::fs::write(home.join(".secret"), "mine").unwrap();
    let root = tempfile::Builder::new()
        .prefix("ui-")
        .tempdir_in(&home)
        .unwrap();
    let repo = root.path().join("repo");
    std::fs::create_dir_all(&repo).unwrap();
    git(&repo, &["init", "-q", "-b", "main"]);
    git(&repo, &["commit", "-q", "--allow-empty", "-m", "init"]);
    git(&repo, &["worktree", "add", "-q", "-b", "task", "../wt"]);
    let wt = root.path().join("wt");
    let admin = repo.join(".git/worktrees/wt");

    let isolation = Isolation::MacUser {
        user: "_worki".into(),
    };
    let backend = isolation.backend();
    backend.ready().expect("agent user set up");
    backend.prepare().unwrap();
    backend
        .grant_access(&Workspace {
            repo: repo.clone(),
            kind: worki_isolation::ProjectKind::Git,
            worktree_root: root.path().to_owned(),
            worktree: Some(wt.clone()),
            agent_dirs: Default::default(),
            logins: Default::default(),
            shared_folder: None,
            resources: Default::default(),
            protected: vec![ProtectedPath {
                path: "tools/hooks".into(),
                is_dir: true,
            }],
            outdated: Default::default(),
        })
        .unwrap();

    let (ok, out) = as_agent(
        &*backend,
        &wt,
        "echo hi > f && git add f && git -c user.name=a -c user.email=a@x commit -qm agent && git log --oneline | head -1",
    );
    assert!(ok && out.contains("agent"), "commit: {out}");

    let secret = home.join(".secret").display().to_string();
    let (ok, out) = as_agent(&*backend, &wt, &format!("cat {secret}"));
    assert!(!ok, "read your home: {out}");

    for (what, script) in [
        ("worktree .git file", "rm -f .git".to_owned()),
        (
            "commondir",
            format!("echo /tmp > {}/commondir", admin.display()),
        ),
        (
            "commondir by rename",
            format!("mv {0}/commondir {0}/c2", admin.display()),
        ),
        (
            "config.worktree",
            format!("echo x > {}/config.worktree", admin.display()),
        ),
        (
            "config.worktree by rename",
            format!("echo x > c; mv -f c {}/config.worktree", admin.display()),
        ),
        ("hook", "echo x > tools/hooks/pre-commit".to_owned()),
        ("hooks by rename", "mv tools moved".to_owned()),
        (
            "repository config",
            format!("echo x >> {}/.git/config", repo.display()),
        ),
    ] {
        let (ok, out) = as_agent(&*backend, &wt, &script);
        assert!(!ok, "{what} replaced: {out}");
    }
    assert_eq!(
        std::fs::read_to_string(admin.join("commondir")).unwrap(),
        "../..\n"
    );
    assert!(wt.join(".git").is_file());

    let status = Command::new("git")
        .args(["status", "--short"])
        .current_dir(&wt)
        .output()
        .unwrap();
    assert!(status.status.success(), "your git in the worktree");
}
