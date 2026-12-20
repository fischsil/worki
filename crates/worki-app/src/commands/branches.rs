use super::*;

#[worki_macros::command]
pub async fn commit_changes(
    state: State<'_, AppState>,
    worktree_path: PathBuf,
    files: Vec<String>,
    message: String,
) -> CmdResult<String> {
    let scope = Scope::worktree(&worktree_path);
    track(state.app.clone(), "Commit", scope, |_| async move {
        state
            .projects
            .commit(&worktree_path, &files, &message)
            .await
    })
    .await
}

#[worki_macros::command]
pub async fn branch_log(
    state: State<'_, AppState>,
    worktree_path: PathBuf,
    base: Option<String>,
) -> CmdResult<Vec<CommitInfo>> {
    state
        .projects
        .branch_log(&worktree_path, base.as_deref())
        .await
        .map_err(err)
}

#[worki_macros::command]
pub async fn update_from_base(
    state: State<'_, AppState>,
    worktree_path: PathBuf,
    base: String,
) -> CmdResult<BaseUpdate> {
    let scope = Scope::worktree(&worktree_path);
    track(
        state.app.clone(),
        format!("Update from {base}"),
        scope,
        |_| async move {
            state
                .projects
                .update_from_base(&worktree_path, &base)
                .await
                .map_err(err)
        },
    )
    .await
}

#[worki_macros::command]
pub async fn pull_request(
    state: State<'_, AppState>,
    worktree_path: PathBuf,
) -> CmdResult<Option<PullRequest>> {
    state
        .projects
        .pull_request(&worktree_path)
        .await
        .map_err(err)
}

#[worki_macros::command]
pub async fn set_pull_request_base(
    state: State<'_, AppState>,
    worktree_path: PathBuf,
    number: u64,
    base: String,
) -> CmdResult<()> {
    state
        .projects
        .set_pull_request_base(&worktree_path, number, &base)
        .await
        .map_err(err)
}

#[worki_macros::command]
pub async fn draft_pull_request(
    state: State<'_, AppState>,
    worktree_path: PathBuf,
    base: String,
    instructions: String,
    writer: Writer,
) -> CmdResult<PrDraft> {
    let scope = Scope::worktree(&worktree_path);
    track(
        state.app.clone(),
        "Draft pull request",
        scope,
        |_| async move {
            state
                .projects
                .draft_pull_request(&worktree_path, &base, &instructions, &writer)
                .await
                .map_err(err)
        },
    )
    .await
}

#[worki_macros::command]
pub async fn draft_commits(
    state: State<'_, AppState>,
    worktree_path: PathBuf,
    files: Vec<String>,
    instructions: String,
    writer: Writer,
) -> CmdResult<Vec<CommitDraft>> {
    let scope = Scope::worktree(&worktree_path);
    track(state.app.clone(), "Draft commits", scope, |_| async move {
        state
            .projects
            .draft_commits(&worktree_path, &files, &instructions, &writer)
            .await
    })
    .await
}

#[worki_macros::command]
pub async fn create_pull_request(
    state: State<'_, AppState>,
    worktree_path: PathBuf,
    base: String,
    title: String,
    body: String,
    draft: bool,
) -> CmdResult<PullRequest> {
    let scope = Scope::worktree(&worktree_path);
    track(
        state.app.clone(),
        "Create pull request",
        scope,
        |_| async move {
            state
                .projects
                .create_pull_request(&worktree_path, &base, &title, &body, draft)
                .await
                .map_err(err)
        },
    )
    .await
}

#[worki_macros::command]
pub async fn compare_base(
    state: State<'_, AppState>,
    worktree_path: PathBuf,
    base: String,
) -> CmdResult<String> {
    state
        .projects
        .compare_base(&worktree_path, &base)
        .await
        .map_err(err)
}

#[worki_macros::command(changes(Worktrees))]
pub async fn retarget_branch(
    state: State<'_, AppState>,
    worktree_path: PathBuf,
    branch: String,
    base: String,
) -> CmdResult<()> {
    state
        .projects
        .retarget_branch(&worktree_path, &branch, &base)
        .await
        .map_err(err)
}

#[worki_macros::command]
pub async fn fetch_remote(state: State<'_, AppState>, worktree_path: PathBuf) -> CmdResult<()> {
    let scope = Scope::worktree(&worktree_path);
    track(state.app.clone(), "Fetch", scope, |_| async move {
        state.projects.fetch(&worktree_path).await
    })
    .await
}

#[worki_macros::command]
pub async fn push_branch(state: State<'_, AppState>, worktree_path: PathBuf) -> CmdResult<()> {
    let scope = Scope::worktree(&worktree_path);
    track(state.app.clone(), "Push", scope, |_| async move {
        state.projects.push(&worktree_path).await
    })
    .await
}

/// A GitHub attachment from a review comment, as a `data:` URL.
#[worki_macros::command]
pub async fn github_image(
    state: State<'_, AppState>,
    worktree_path: PathBuf,
    url: String,
) -> CmdResult<String> {
    state
        .projects
        .github_image(&worktree_path, &url)
        .await
        .map_err(err)
}

#[worki_macros::command]
pub async fn pr_failed_checks(
    state: State<'_, AppState>,
    worktree_path: PathBuf,
    number: u64,
) -> CmdResult<Vec<FailedCheck>> {
    state
        .projects
        .pr_failed_checks(&worktree_path, number)
        .await
        .map_err(err)
}

#[worki_macros::command]
pub async fn pr_review_comments(
    state: State<'_, AppState>,
    worktree_path: PathBuf,
    number: u64,
) -> CmdResult<Vec<PrComment>> {
    state
        .projects
        .pr_review_comments(&worktree_path, number)
        .await
        .map_err(err)
}

#[worki_macros::command]
pub async fn branch_changes(
    state: State<'_, AppState>,
    worktree_path: PathBuf,
    base: String,
) -> CmdResult<BranchChanges> {
    state
        .projects
        .branch_changes(&worktree_path, &base)
        .await
        .map_err(err)
}
