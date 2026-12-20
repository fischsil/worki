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
    ProjectService::new(Store::in_memory().unwrap()).with_ideas(home.join("ideas"), delete)
}

async fn idea(svc: &ProjectService, home: &Path, name: &str) -> Project {
    let project = svc.create_idea(name).await.unwrap();
    let patch = ProjectPatch {
        worktree_root: Some(home.join("worktrees")),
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
async fn an_idea_is_a_repository_worktrees_can_start_from() {
    let home = tempfile::tempdir().unwrap();
    let svc = service(home.path());
    let project = idea(&svc, home.path(), "  Photo Map! ").await;
    assert_eq!(project.name, "Photo Map!");
    assert_eq!(project.kind, ProjectKind::Git);
    assert_eq!(project.default_base, "main");
    assert!(home.path().join("ideas/photo-map/.git").is_dir());
    assert!(worktree(&svc, &project, "first").await.is_dir());
}

#[tokio::test]
async fn refuses_names_without_a_folder_name_and_taken_ones() {
    let home = tempfile::tempdir().unwrap();
    let svc = service(home.path());
    for name in ["", "  ", "/../", "日本"] {
        assert!(matches!(
            svc.create_idea(name).await,
            Err(Error::InvalidIdeaName(_))
        ));
    }
    let taken = home.path().join("ideas/taken");
    std::fs::create_dir_all(&taken).unwrap();
    std::fs::write(taken.join("note"), "keep").unwrap();
    assert!(matches!(
        svc.create_idea("Taken").await,
        Err(Error::PathExists(_))
    ));
    assert!(taken.join("note").exists());
}

#[tokio::test]
async fn deleting_an_idea_takes_its_worktrees_and_nothing_else() {
    let home = tempfile::tempdir().unwrap();
    let svc = service(home.path());
    let project = idea(&svc, home.path(), "one").await;
    let other = idea(&svc, home.path(), "two").await;
    let mine = worktree(&svc, &project, "mine").await;
    let theirs = worktree(&svc, &other, "theirs").await;

    let replaced = worktree(&svc, &project, "replaced").await;
    std::fs::remove_dir_all(&replaced).unwrap();
    std::fs::create_dir(&replaced).unwrap();

    let files = svc.idea_files(&project.id).await.unwrap().unwrap();
    assert_eq!(files.worktrees, [mine.canonicalize().unwrap()]);
    assert_eq!(svc.delete_idea(&project.id).await.unwrap(), None);
    assert!(!mine.exists() && !project.repo_path.exists());
    assert!(theirs.exists() && other.repo_path.exists() && replaced.exists());
    assert_eq!(svc.list_projects().unwrap().len(), 1);
}

#[tokio::test]
async fn removing_an_idea_keeps_its_files() {
    let home = tempfile::tempdir().unwrap();
    let svc = service(home.path());
    let project = idea(&svc, home.path(), "kept").await;
    svc.remove_project(&project.id).await.unwrap();
    assert!(project.repo_path.exists());
}

#[tokio::test]
async fn never_deletes_a_project_outside_the_ideas_folder() {
    let home = tempfile::tempdir().unwrap();
    let svc = service(home.path());
    let outside = service(&home.path().join("elsewhere"));
    let repo = outside.create_idea("real").await.unwrap().repo_path;
    let project = svc.add_project(&repo).await.unwrap();
    std::fs::create_dir_all(home.path().join("ideas")).unwrap();

    assert!(svc.idea_files(&project.id).await.unwrap().is_none());
    assert!(matches!(
        svc.delete_idea(&project.id).await,
        Err(Error::NotAnIdea(_))
    ));
    assert!(repo.exists());
    assert_eq!(svc.list_projects().unwrap().len(), 1);
}

#[cfg(unix)]
#[tokio::test]
async fn a_link_in_the_ideas_folder_is_not_an_idea() {
    let home = tempfile::tempdir().unwrap();
    let svc = service(home.path());
    let target = home.path().join("notes");
    let link = home.path().join("ideas/link");
    std::fs::create_dir_all(&target).unwrap();
    std::fs::create_dir_all(home.path().join("ideas")).unwrap();
    std::os::unix::fs::symlink(&target, &link).unwrap();
    let project = svc.add_project(&link).await.unwrap();
    assert!(svc.idea_files(&project.id).await.unwrap().is_none());
}

#[tokio::test]
async fn files_that_stay_are_named_in_a_warning() {
    let home = tempfile::tempdir().unwrap();
    let svc =
        service(home.path()).with_ideas(home.path().join("ideas"), |_| anyhow::bail!("no Trash"));
    let project = svc.create_idea("stuck").await.unwrap();
    let warning = svc.delete_idea(&project.id).await.unwrap().unwrap();
    assert!(warning.contains("stuck") && warning.contains("no Trash"));
    assert!(svc.list_projects().unwrap().is_empty());
}
