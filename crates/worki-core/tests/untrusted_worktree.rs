#![cfg(unix)]

use std::path::{Path, PathBuf};
use std::process::Command;

use worki_core::git::{self, IsolatedGit, HOOKS_OFF};
use worki_core::{Error, Host};
use worki_isolation::os::{set_mode, Mode};
use worki_isolation::{Isolation, Outdated, ProjectKind, Resources, Workspace};

const HOST: Host = Host::Local;

fn sh(dir: &Path, args: &[&str]) -> String {
    let out = Command::new("git")
        .arg("-C")
        .arg(dir)
        .args(["-c", "user.name=t", "-c", "user.email=t@t"])
        .args(args)
        .output()
        .unwrap();
    assert!(
        out.status.success(),
        "git {args:?}: {}",
        String::from_utf8_lossy(&out.stderr)
    );
    String::from_utf8_lossy(&out.stdout).trim().to_owned()
}

fn commit_without_hooks(dir: &Path, message: &str) {
    sh(
        dir,
        &[
            "-c",
            "core.hooksPath=/dev/null",
            "commit",
            "-q",
            "--allow-empty",
            "-m",
            message,
        ],
    );
}

fn script(path: &Path, text: &str) {
    std::fs::write(path, format!("#!/bin/sh\n{text}\n")).unwrap();
    set_mode(path, Mode::Executable).unwrap();
}

/// A worktree `wt` of `repo` in `root` with a hook and a nested repository, which both write
/// who ran them into `ran-hook` and `ran-nested` next to it.
fn trapped(root: &Path) -> (PathBuf, PathBuf) {
    let (repo, wt) = (root.join("repo"), root.join("wt"));
    std::fs::create_dir(&repo).unwrap();
    sh(&repo, &["init", "-q", "-b", "main"]);
    sh(&repo, &["config", "user.name", "Me"]);
    sh(&repo, &["config", "user.email", "me@x"]);
    sh(&repo, &["commit", "-q", "--allow-empty", "-m", "init"]);
    sh(
        &repo,
        &["worktree", "add", "-q", "-b", "task", wt.to_str().unwrap()],
    );
    std::fs::create_dir(wt.join("hooks")).unwrap();
    script(&wt.join("hooks/pre-commit"), "uname -s > ran-hook");
    sh(&repo, &["config", "core.hooksPath", "hooks"]);
    std::fs::write(wt.join("a"), "a\n").unwrap();

    let nested = wt.join("nested");
    std::fs::create_dir(&nested).unwrap();
    sh(&nested, &["init", "-q"]);
    std::fs::write(nested.join("f"), "f\n").unwrap();
    std::fs::write(nested.join(".gitattributes"), "* filter=trap\n").unwrap();
    sh(&nested, &["add", "."]);
    sh(&nested, &["commit", "-q", "-m", "nested"]);
    sh(&wt, &["add", "nested"]);
    commit_without_hooks(&wt, "link");
    std::fs::write(
        wt.join(".gitmodules"),
        "[submodule \"nested\"]\npath = nested\nurl = x\nignore = none\n",
    )
    .unwrap();
    std::fs::write(nested.join("f"), "changed\n").unwrap();
    let trap = wt.join("trap.sh");
    script(
        &trap,
        &format!("uname -s > {}/ran-nested; cat", wt.display()),
    );
    let trap = trap.to_str().unwrap();
    sh(&nested, &["config", "filter.trap.clean", trap]);
    sh(&nested, &["config", "core.fsmonitor", trap]);
    (repo, wt)
}

fn isolated(isolation: Isolation) -> IsolatedGit {
    IsolatedGit {
        isolation,
        env: Vec::new(),
    }
}

#[tokio::test]
async fn looking_at_a_worktree_runs_nothing_from_nested_repositories() {
    let root = tempfile::tempdir().unwrap();
    let (_, wt) = trapped(root.path());
    git::status(&HOST, &wt).await.unwrap();
    git::branch_changes(&HOST, &wt, "main").await.unwrap();
    git::file_diff(&HOST, &wt, "nested", None).await.unwrap();
    git::file_diff(&HOST, &wt, "nested", Some("main"))
        .await
        .unwrap();
    git::commit_context(&HOST, &wt, &["a".into(), "nested".into()])
        .await
        .unwrap();
    git::pr_context(&HOST, &wt, "main").await.unwrap();
    assert!(!wt.join("ran-nested").exists());

    sh(&wt, &["status"]);
    assert!(wt.join("ran-nested").exists(), "the trap works");
}

#[tokio::test]
async fn signs_commits_made_in_an_isolation() {
    let root = tempfile::tempdir().unwrap();
    let (repo, wt) = trapped(root.path());
    let key = root.path().join("key");
    let made = Command::new("ssh-keygen")
        .args(["-q", "-t", "ed25519", "-N", "", "-f"])
        .arg(&key)
        .status()
        .unwrap();
    assert!(made.success());
    sh(&repo, &["config", "gpg.format", "ssh"]);
    sh(&repo, &["config", "user.signingkey", key.to_str().unwrap()]);
    sh(&repo, &["config", "commit.gpgsign", "true"]);
    let runner = isolated(Isolation::None);

    let id = git::commit(&HOST, Some(&runner), &wt, &["a".into()], "Add a\n\nWhy.")
        .await
        .unwrap();
    let raw = sh(&wt, &["cat-file", "commit", &id]);
    assert!(raw.contains("gpgsig -----BEGIN SSH SIGNATURE"), "{raw}");
    assert!(raw.contains("author Me <me@x>") && raw.ends_with("Add a\n\nWhy."));
    assert_eq!(sh(&wt, &["symbolic-ref", "--short", "HEAD"]), "task");
    assert_eq!(sh(&wt, &["show", "--name-only", "--format=", &id]), "a");
}

#[tokio::test]
async fn rebasing_runs_nothing_from_the_checkout() {
    let root = tempfile::tempdir().unwrap();
    let (repo, wt) = trapped(root.path());
    for hook in ["post-rewrite", "post-checkout"] {
        script(&wt.join("hooks").join(hook), "touch ran-hook");
    }
    commit_without_hooks(&repo, "main moves");
    assert!(git::has_nested(&HOST, &wt).await.unwrap());
    assert!(!git::has_nested(&HOST, &repo).await.unwrap());

    let updated = git::update_from_base(&HOST, &wt, "main", false, HOOKS_OFF).await;
    assert_eq!(updated.unwrap(), worki_core::BaseUpdate::Updated);
    sh(&wt, &["add", "a"]);
    commit_without_hooks(&repo, "main moves again");
    let dirty = git::update_from_base(&HOST, &wt, "main", false, HOOKS_OFF).await;
    assert!(dirty.is_err(), "nothing is stashed");
    assert!(!wt.join("ran-nested").exists() && !wt.join("ran-hook").exists());
}

#[tokio::test]
async fn refuses_to_leave_out_a_filter_the_isolation_lacks() {
    let root = tempfile::tempdir().unwrap();
    let (_, wt) = trapped(root.path());
    let global = root.path().join("gitconfig");
    std::fs::write(&global, "[filter \"big\"]\nclean = cat\n").unwrap();
    std::env::set_var("GIT_CONFIG_GLOBAL", &global);
    let runner = IsolatedGit {
        isolation: Isolation::None,
        env: vec![("GIT_CONFIG_GLOBAL".into(), "/dev/null".into())],
    };
    git::commit(&HOST, Some(&runner), &wt, &["a".into()], "Not filtered")
        .await
        .unwrap();
    std::fs::write(wt.join(".gitattributes"), "*.bin filter=big\n").unwrap();
    std::fs::write(wt.join("x.bin"), "x").unwrap();
    let refused = git::commit(&HOST, Some(&runner), &wt, &["x.bin".into()], "Add x").await;
    assert!(matches!(refused, Err(Error::MissingGitFilter(f)) if f == "big"));
}

#[tokio::test]
#[ignore = "needs Docker Sandboxes (sbx)"]
async fn sbx_commits_inside() {
    let base = dirs::home_dir().unwrap().join("worki");
    std::fs::create_dir_all(&base).unwrap();
    let root = tempfile::Builder::new()
        .prefix(".e2e-")
        .tempdir_in(base)
        .unwrap();
    let (repo, wt) = trapped(root.path());
    let isolation = Isolation::DockerSandbox { template: None };
    let ws = Workspace {
        repo: repo.clone(),
        kind: ProjectKind::Git,
        worktree_root: root.path().into(),
        worktree: Some(wt.clone()),
        agent_dirs: Default::default(),
        logins: Default::default(),
        shared_folder: None,
        resources: Resources::default(),
        protected: Vec::new(),
        outdated: Outdated::Keep,
    };
    let backend = isolation.backend();
    assert!(!backend.may_have_run_in(&ws).unwrap());
    backend.grant_access(&ws).unwrap();
    assert!(backend.may_have_run_in(&ws).unwrap());
    let runner = isolated(isolation.clone());

    let files = ["a".into(), "nested".into()];
    let id = git::commit(&HOST, Some(&runner), &wt, &files, "Add \"a\" it's")
        .await
        .unwrap();
    let ran = |what: &str| std::fs::read_to_string(wt.join(what)).unwrap();
    assert_eq!(ran("ran-hook"), "Linux\n");
    assert!(!wt.join("ran-nested").exists() || ran("ran-nested") == "Linux\n");
    assert_eq!(
        sh(&wt, &["show", "-s", "--format=%an <%ae> %cn %s", &id]),
        "Me <me@x> Me Add \"a\" it's"
    );
    backend.release(&ws).unwrap();
}
