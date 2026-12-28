use super::*;

#[test]
fn isolated_agents_need_a_linked_worktree() {
    let dir = tempfile::tempdir().unwrap();
    let repo = dir.path().join("repo");
    let wt = dir.path().join("wt");
    std::fs::create_dir_all(&repo).unwrap();
    std::fs::create_dir_all(&wt).unwrap();
    let err = linked_worktree(&repo, &repo.join(".")).unwrap_err();
    assert!(err.to_string().contains("only runs agents in worktrees"));
    assert_eq!(
        linked_worktree(&repo, &wt).unwrap(),
        wt.canonicalize().unwrap()
    );
}

fn backend() -> MacUser {
    MacUser {
        user: "_worki_test_no_such_user".into(),
        human: "me".into(),
    }
}

#[test]
fn rejects_env_names_that_could_smuggle_options() {
    let req = LaunchRequest {
        cwd: "/w".into(),
        command: None,
        interactive: true,
        stdin: false,
        env: vec![("A,LD_PRELOAD".into(), "x".into())],
        session: None,
    };
    assert!(backend().launch(&req).is_err());
}

#[test]
fn shares_only_the_binary_from_a_general_bin_folder() {
    let dir = tempfile::tempdir().unwrap();
    let home = dir.path().canonicalize().unwrap();
    for bin in [".local/bin", "bin", ".codex/bin"] {
        std::fs::create_dir_all(home.join(bin)).unwrap();
    }
    let install = |binary: &str| install_of(&home.join(binary), Some(&home)).unwrap();
    assert_eq!(install(".local/bin/agy"), home.join(".local/bin/agy"));
    assert_eq!(install("bin/tool"), home.join("bin/tool"));
    assert_eq!(install(".codex/bin/codex"), home.join(".codex/bin"));
}
