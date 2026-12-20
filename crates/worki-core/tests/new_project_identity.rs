use worki_core::store::Store;
use worki_core::*;

#[tokio::test]
async fn a_missing_git_identity_leaves_no_folder_behind() {
    let home = tempfile::tempdir().unwrap();
    let config = home.path().join("gitconfig");
    std::fs::write(&config, "[user]\n\tuseConfigOnly = true\n").unwrap();
    std::env::set_var("GIT_CONFIG_GLOBAL", &config);
    std::env::set_var("GIT_CONFIG_NOSYSTEM", "1");
    for name in ["AUTHOR", "COMMITTER"] {
        std::env::remove_var(format!("GIT_{name}_NAME"));
        std::env::remove_var(format!("GIT_{name}_EMAIL"));
    }
    std::env::remove_var("EMAIL");

    let svc = ProjectService::new(Store::in_memory().unwrap())
        .with_worki_dir(home.path().join("worki"), |_| Ok(()));
    let result = svc.create_project("nobody").await;
    assert!(matches!(result, Err(Error::NoGitIdentity)), "{result:?}");
    assert!(!home.path().join("worki/nobody").exists());
    assert!(svc.list_projects().unwrap().is_empty());
}
