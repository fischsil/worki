use super::*;

#[worki_macros::command]
pub async fn setup_scripts(state: State<'_, AppState>, id: String) -> CmdResult<SetupScripts> {
    state.projects.setup_scripts(&id).await.map_err(err)
}

#[worki_macros::command]
pub async fn list_worktrees(
    state: State<'_, AppState>,
    project_id: String,
) -> CmdResult<Vec<Worktree>> {
    state
        .projects
        .list_worktrees(&project_id)
        .await
        .map_err(err)
}

#[worki_macros::command]
pub async fn list_branches(
    state: State<'_, AppState>,
    project_id: String,
) -> CmdResult<Vec<String>> {
    state.projects.list_branches(&project_id).await.map_err(err)
}

#[worki_macros::command]
pub async fn worktree_status(
    state: State<'_, AppState>,
    path: PathBuf,
) -> CmdResult<WorktreeStatus> {
    state.projects.worktree_status(&path).await.map_err(err)
}

#[worki_macros::command]
pub async fn file_diff(
    state: State<'_, AppState>,
    worktree_path: PathBuf,
    file: String,
    base: Option<String>,
) -> CmdResult<String> {
    state
        .projects
        .file_diff(&worktree_path, &file, base.as_deref())
        .await
        .map_err(err)
}

#[worki_macros::command]
pub async fn environment_templates(
    state: State<'_, AppState>,
    isolation: Isolation,
) -> CmdResult<Vec<String>> {
    state
        .projects
        .environment_templates(isolation)
        .await
        .map_err(err)
}

#[worki_macros::command]
pub async fn snapshots(state: State<'_, AppState>) -> CmdResult<Vec<Snapshot>> {
    state.projects.snapshots().await.map_err(err)
}

#[worki_macros::command(changes(EnvironmentTemplates))]
pub async fn delete_snapshot(
    state: State<'_, AppState>,
    engine: SnapshotEngine,
    name: String,
) -> CmdResult<()> {
    let title = format!("Delete snapshot {name}");
    track(state.app.clone(), title, Scope::default(), |_| async move {
        state.projects.delete_snapshot(engine, &name).await
    })
    .await
}

#[worki_macros::command]
pub fn snapshot_cleanup(state: State<'_, AppState>) -> CmdResult<String> {
    state.projects.snapshot_cleanup().map_err(err)
}

#[worki_macros::command(changes(SnapshotCleanup))]
pub fn set_snapshot_cleanup(state: State<'_, AppState>, script: String) -> CmdResult<()> {
    state.projects.set_snapshot_cleanup(&script).map_err(err)
}

#[worki_macros::command(changes(EnvironmentTemplates, Projects, Sessions, WorktreeIsolation))]
pub async fn save_environment_template(
    state: State<'_, AppState>,
    project_id: String,
    worktree_path: PathBuf,
    tag: String,
    use_for_project: bool,
) -> CmdResult<Project> {
    let scope = Scope::worktree(&worktree_path).in_project(&project_id);
    track(
        state.app.clone(),
        format!("Save snapshot {tag}"),
        scope,
        |log| async move {
            state
                .projects
                .save_environment_template(&project_id, &worktree_path, &tag, use_for_project, {
                    let log = log.clone();
                    move |line| log.line(line)
                })
                .await
                .map_err(err)
        },
    )
    .await
}

#[worki_macros::command(changes(Worktrees, Branches))]
pub async fn create_worktree(
    state: State<'_, AppState>,
    project_id: String,
    req: CreateWorktree,
) -> CmdResult<CreatedWorktree> {
    create_worktree_tracked(state, project_id, req).await
}

/// Creates a worktree as an activity, with its steps and setup output in the activity log.
pub(crate) async fn create_worktree_tracked(
    state: &AppState,
    project_id: String,
    req: CreateWorktree,
) -> CmdResult<CreatedWorktree> {
    let title = format!("Create worktree {}", req.name);
    let project = state.projects.project(&project_id).map_err(err)?;
    let path = ProjectService::new_worktree_path(&project, &req.name);
    let scope = Scope::worktree(path).in_project(&project_id);
    track(state.app.clone(), title, scope, |log| async move {
        let created = state
            .projects
            .create_worktree(&project_id, req, {
                let log = log.clone();
                move |line| log.line(line)
            })
            .await
            .map_err(err)?;
        if let Some(e) = &created.setup_error {
            log.fail(format!("The setup script failed: {e}"));
        }
        Ok::<_, String>(created)
    })
    .await
}

#[worki_macros::command]
pub async fn open_pull_requests(
    state: State<'_, AppState>,
    project_id: String,
    only_requested: bool,
) -> CmdResult<Vec<OpenPullRequest>> {
    state
        .projects
        .open_pull_requests(&project_id, only_requested)
        .await
        .map_err(err)
}

#[worki_macros::command(changes(Worktrees, Branches))]
pub async fn create_pr_worktree(
    state: State<'_, AppState>,
    project_id: String,
    req: CreatePrWorktree,
) -> CmdResult<CreatedWorktree> {
    let title = format!("Create worktree for #{}", req.number);
    let project = state.projects.project(&project_id).map_err(err)?;
    let path = ProjectService::new_worktree_path(&project, &req.branch);
    let scope = Scope::worktree(path).in_project(&project_id);
    track(state.app.clone(), title, scope, |log| async move {
        let created = state
            .projects
            .create_pr_worktree(&project_id, req, {
                let log = log.clone();
                move |line| log.line(line)
            })
            .await
            .map_err(err)?;
        if let Some(e) = &created.setup_error {
            log.fail(format!("The setup script failed: {e}"));
        }
        Ok::<_, String>(created)
    })
    .await
}

#[worki_macros::command(changes(Worktrees, Branches))]
pub async fn remove_worktree(
    state: State<'_, AppState>,
    project_id: String,
    req: RemoveWorktree,
) -> CmdResult<()> {
    let conversations = conversations_in(state, &project_id, &req.path);
    state.close_sessions(|s| s.worktree_path == req.path);
    let scope = Scope::worktree(&req.path).in_project(&project_id);
    track(
        state.app.clone(),
        "Remove worktree",
        scope,
        |log| async move {
            log.step("Deleting the agents' conversations…");
            discard_conversations(state, conversations).await;
            log.step("Removing the worktree and its environment…");
            state
                .projects
                .remove_worktree(&project_id, req)
                .await
                .map_err(err)
        },
    )
    .await
}

/// Every agent conversation worki knows of in `worktree`: open, reopened at start, or a job run's.
pub(super) fn conversations_in(
    state: &AppState,
    project_id: &str,
    worktree: &Path,
) -> Vec<Conversation> {
    let open = state
        .sessions
        .list()
        .into_iter()
        .filter(|s| s.worktree_path == worktree)
        .filter_map(|s| {
            Some(Conversation {
                session_id: s.id,
                project_id: project_id.into(),
                worktree: s.worktree_path,
                profile_id: s.profile_id?,
            })
        });
    let known = state
        .projects
        .conversations_in(worktree)
        .unwrap_or_default();
    let mut seen = HashSet::new();
    open.chain(known)
        .filter(|c| seen.insert(c.session_id.clone()))
        .collect()
}
