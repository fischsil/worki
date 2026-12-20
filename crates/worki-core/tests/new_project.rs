use std::path::{Path, PathBuf};

use worki_core::store::Store;
use worki_core::*;

fn delete(path: &Path) -> anyhow::Result<()> {
    Ok(std::fs::remove_dir_all(path)?)
}

fn service(home: &Path) -> ProjectService {
    static IDENTITY: std::sync::Once = std::sync::Once::new();
    IDENTITY.call_once(|| {
        for who in ["AUTHOR", "COMMITTER"] {
            std::env::set_var(format!("GIT_{who}_NAME"), "t");
            std::env::set_var(format!("GIT_{who}_EMAIL"), "t@t");
        }
    });
    ProjectService::new(Store::in_memory().unwrap()).with_worki_dir(home.join("worki"), delete)
}

async fn create(svc: &ProjectService, home: &Path, name: &str) -> Project {
    let project = svc.create_project(name).await.unwrap();
    let patch = ProjectPatch {
        worktree_root: Some(home.join("worki/worktrees").join(&project.name)),
        ..Default::default()
    };
    svc.update_project(&project.id, patch).unwrap()
}

async fn worktree(svc: &ProjectService, project: &Project, name: &str) -> PathBuf {
    let req = CreateWorktree {
        name: name.into(),
        base: project.default_base.clone(),
        run_setup: false,
        isolation: Default::default(),
    };
    let created = svc.create_worktree(&project.id, req, |_| {}).await.unwrap();
    created.worktree.path
}

#[tokio::test]
async fn a_new_project_is_a_repository_worktrees_can_start_from() {
    let home = tempfile::tempdir().unwrap();
    let svc = service(home.path());
    let project = create(&svc, home.path(), "  Photo Map! ").await;
    assert_eq!(project.name, "Photo Map!");
    assert_eq!(project.kind, ProjectKind::Git);
    assert_eq!(project.default_base, "main");
    assert!(home.path().join("worki/photo-map/.git").is_dir());
    assert!(worktree(&svc, &project, "first").await.is_dir());
}

#[tokio::test]
async fn refuses_names_without_a_folder_name_and_taken_ones() {
    let home = tempfile::tempdir().unwrap();
    let svc = service(home.path());
    for name in ["", "  ", "/../", "日本"] {
        assert!(matches!(
            svc.create_project(name).await,
            Err(Error::InvalidProjectName(_))
        ));
    }
    let taken = home.path().join("worki/taken");
    std::fs::create_dir_all(&taken).unwrap();
    std::fs::write(taken.join("note"), "keep").unwrap();
    assert!(matches!(
        svc.create_project("Taken").await,
        Err(Error::PathExists(_))
    ));
    assert!(taken.join("note").exists());
}

#[tokio::test]
async fn deleting_a_project_takes_its_worktrees_and_nothing_else() {
    let home = tempfile::tempdir().unwrap();
    let svc = service(home.path());
    let project = create(&svc, home.path(), "one").await;
    let other = create(&svc, home.path(), "two").await;
    let mine = worktree(&svc, &project, "mine").await;
    let theirs = worktree(&svc, &other, "theirs").await;

    let replaced = worktree(&svc, &project, "replaced").await;
    std::fs::remove_dir_all(&replaced).unwrap();
    std::fs::create_dir(&replaced).unwrap();

    let files = svc.project_files(&project.id).await.unwrap().unwrap();
    assert_eq!(files.worktrees, [mine.canonicalize().unwrap()]);
    assert_eq!(svc.delete_project(&project.id).await.unwrap(), None);
    assert!(!mine.exists() && !project.repo_path.exists());
    assert!(theirs.exists() && other.repo_path.exists() && replaced.exists());
    assert_eq!(svc.list_projects().unwrap().len(), 1);
}

#[tokio::test]
async fn removing_a_project_keeps_its_files() {
    let home = tempfile::tempdir().unwrap();
    let svc = service(home.path());
    let project = create(&svc, home.path(), "kept").await;
    svc.remove_project(&project.id).await.unwrap();
    assert!(project.repo_path.exists());
}

#[tokio::test]
async fn never_deletes_a_project_outside_the_worki_folder() {
    let home = tempfile::tempdir().unwrap();
    let svc = service(home.path());
    let outside = service(&home.path().join("elsewhere"));
    let repo = outside.create_project("real").await.unwrap().repo_path;
    let project = svc.add_project(&repo).await.unwrap();
    std::fs::create_dir_all(home.path().join("worki")).unwrap();

    assert!(svc.project_files(&project.id).await.unwrap().is_none());
    assert!(matches!(
        svc.delete_project(&project.id).await,
        Err(Error::NotInWorkiFolder(_))
    ));
    assert!(repo.exists());
    assert_eq!(svc.list_projects().unwrap().len(), 1);
}

#[cfg(unix)]
#[tokio::test]
async fn never_deletes_what_a_link_in_the_worki_folder_points_to() {
    let home = tempfile::tempdir().unwrap();
    let svc = service(home.path());
    let target = home.path().join("notes");
    let link = home.path().join("worki/link");
    std::fs::create_dir_all(&target).unwrap();
    std::fs::create_dir_all(home.path().join("worki")).unwrap();
    std::os::unix::fs::symlink(&target, &link).unwrap();
    let project = svc.add_project(&link).await.unwrap();
    assert!(svc.project_files(&project.id).await.unwrap().is_none());
}

#[tokio::test]
async fn files_that_stay_are_named_in_a_warning() {
    let home = tempfile::tempdir().unwrap();
    let svc = service(home.path())
        .with_worki_dir(home.path().join("worki"), |_| anyhow::bail!("no Trash"));
    let project = svc.create_project("stuck").await.unwrap();
    let warning = svc.delete_project(&project.id).await.unwrap().unwrap();
    assert!(warning.contains("stuck") && warning.contains("no Trash"));
    assert!(svc.list_projects().unwrap().is_empty());
}

#[tokio::test]
async fn the_worktrees_folder_is_neither_a_name_nor_deletable() {
    let home = tempfile::tempdir().unwrap();
    let svc = service(home.path());
    assert!(matches!(
        svc.create_project("Worktrees").await,
        Err(Error::PathExists(_))
    ));
    let worktrees = home.path().join("worki/worktrees");
    std::fs::create_dir_all(&worktrees).unwrap();
    let project = svc.add_project(&worktrees).await.unwrap();
    assert!(svc.project_files(&project.id).await.unwrap().is_none());
}
