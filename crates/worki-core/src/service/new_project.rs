use super::*;

/// What deleting a project moves to the Trash.
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ProjectFiles {
    pub folder: PathBuf,
    pub worktrees: Vec<PathBuf>,
}

impl ProjectService {
    /// Creates a git repository for `name` in worki's folder and adds it as a project.
    pub async fn create_project(&self, name: &str) -> Result<Project> {
        let name = name.trim();
        if !name.contains(|c: char| c.is_ascii_alphanumeric()) {
            return Err(Error::InvalidProjectName(name.into()));
        }
        let slug = paths::slug(name);
        let folder = self.worki_dir.join(&slug);
        if slug == paths::WORKTREES {
            return Err(Error::PathExists(folder));
        }
        std::fs::create_dir_all(&self.worki_dir)?;
        std::fs::create_dir(&folder).map_err(|e| match e.kind() {
            std::io::ErrorKind::AlreadyExists => Error::PathExists(folder.clone()),
            _ => e.into(),
        })?;
        let added = async {
            git::init(&Host::Local, &folder).await?;
            self.add_project_on(Host::Local, None, &folder, Some(name))
                .await
        }
        .await;
        if added.is_err() {
            std::fs::remove_dir_all(&folder).ok();
        }
        added
    }

    /// The files that belong to the project, or `None` unless it lives directly in worki's
    /// folder.
    pub async fn project_files(&self, id: &str) -> Result<Option<ProjectFiles>> {
        let project = self.store.get_project(id)?;
        if project.remote.is_some() {
            return Ok(None);
        }
        let (Ok(folder), Ok(worki)) = (
            project.repo_path.canonicalize(),
            self.worki_dir.canonicalize(),
        ) else {
            return Ok(None);
        };
        if folder.parent() != Some(&worki) || folder.ends_with(paths::WORKTREES) {
            return Ok(None);
        }
        let mut worktrees = Vec::new();
        if let (false, Ok(root)) = (project.is_folder(), project.worktree_root.canonicalize()) {
            for worktree in git::worktrees(&Host::Local, &folder).await? {
                let Ok(path) = worktree.path.canonicalize() else {
                    continue;
                };
                let inside = path != root && path.starts_with(&root) && !path.starts_with(&folder);
                if inside && self.belongs_to(&path, &folder).await {
                    worktrees.push(path);
                }
            }
        }
        Ok(Some(ProjectFiles { folder, worktrees }))
    }

    /// The repository's own list can name a folder that has since become something else.
    async fn belongs_to(&self, worktree: &Path, repo: &Path) -> bool {
        matches!(
            git::main_checkout(&Host::Local, worktree).await,
            Ok(Some(main)) if worki_isolation::same_dir(&main, repo)
        )
    }

    /// Removes a project from worki and moves its files to the Trash. Files that can't be moved
    /// stay, with a warning each.
    pub async fn delete_project(&self, id: &str) -> Result<Option<String>> {
        let Some(files) = self.project_files(id).await? else {
            return Err(Error::NotInWorkiFolder(
                self.store.get_project(id)?.repo_path,
            ));
        };
        let mut warnings: Vec<String> = self.remove_project(id).await?.into_iter().collect();
        let move_to_trash = self.move_to_trash;
        let left = blocking(move || {
            let paths = files.worktrees.iter().chain([&files.folder]);
            Ok(paths
                .filter_map(|path| {
                    let e = move_to_trash(path).err()?;
                    Some(format!(
                        "Couldn't move {} to the Trash: {e:#}",
                        path.display()
                    ))
                })
                .collect::<Vec<_>>())
        })
        .await?;
        warnings.extend(left);
        Ok((!warnings.is_empty()).then(|| warnings.join("\n")))
    }
}
