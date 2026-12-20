use super::*;

/// Starts the agent sessions that were open when worki last quit again, all at once, resuming
/// their conversations.
#[worki_macros::command]
pub async fn restore_agent_sessions(
    app: App,
    state: State<'_, AppState>,
) -> CmdResult<RestoreReport> {
    static RESTORED: AtomicBool = AtomicBool::new(false);
    if RESTORED.swap(true, Ordering::SeqCst) {
        return Ok(RestoreReport::default());
    }
    let saved = state.projects.saved_sessions().map_err(err)?;
    let profiles = state.projects.agent_settings().map_err(err)?.profiles;
    let running = state.sessions.list();
    let mut report = RestoreReport::default();
    let mut tasks = Vec::new();
    for s in saved {
        if running.iter().any(|r| r.id == s.id) {
            continue;
        }
        let project = match state.projects.project(&s.project_id) {
            Ok(p) if p.remote.is_some() || s.worktree_path.is_dir() => p,
            _ => {
                state.projects.forget_session(&s.id).ok();
                continue;
            }
        };
        let main = project.is_main_checkout(&s.worktree_path);
        let agent = profiles
            .iter()
            .find(|p| p.id == s.profile_id)
            .map_or(s.profile_id.as_str(), |p| p.name.as_str());
        let place = if main {
            format!("{} (main checkout)", project.name)
        } else {
            session_name(&project, &s.worktree_path)
        };
        let user_isolation = matches!(
            state
                .projects
                .isolation_for_worktree(&project, &s.worktree_path),
            Ok(Isolation::MacUser { .. })
        );
        if main && user_isolation {
            state.projects.forget_session(&s.id).ok();
            report.failed.push(format!(
                "{agent} in {place}: {}",
                worki_isolation::main_checkout_refused(&s.worktree_path)
            ));
            continue;
        }
        let label = format!("{agent} in {place}");
        let app = app.clone();
        tasks.push(crate::runtime::spawn(async move {
            let state = app.state::<AppState>();
            let id = s.id.clone();
            let started = if s.chat {
                continue_chat(state, &project, s.worktree_path, s.profile_id, s.id).await
            } else {
                start_session(
                    state,
                    s.project_id,
                    s.worktree_path,
                    Some(s.profile_id),
                    Some(s.id),
                    None,
                    120,
                    32,
                )
                .await
            };
            started
                .map(drop)
                .inspect_err(|e| tracing::warn!("resuming session {id}: {e}"))
                .map_err(|e| format!("{label}: {e}"))
        }));
    }
    for task in tasks {
        match task.await.map_err(err).and_then(|r| r) {
            Ok(()) => report.started += 1,
            Err(e) => report.failed.push(e),
        }
    }
    Ok(report)
}

#[derive(Default, serde::Serialize)]
pub struct RestoreReport {
    started: usize,
    failed: Vec<String>,
}

/// The kept-alive remote session behind `info`, if it has one.
pub(super) fn remote_of(state: &AppState, info: &SessionInfo) -> Option<Ssh> {
    if !info.resumable {
        return None;
    }
    match state.projects.host_for_path(&info.worktree_path).ok()? {
        Host::Ssh(target) => Some(Ssh::new(target, true)),
        Host::Local => None,
    }
}

pub(super) fn session_info(state: &AppState, id: &str) -> CmdResult<SessionInfo> {
    state
        .sessions
        .list()
        .into_iter()
        .find(|s| s.id == id)
        .ok_or_else(|| format!("no session {id}"))
}

pub(super) fn attach_spec(
    host: &Ssh,
    project: &Project,
    info: SessionInfo,
    cols: u16,
    rows: u16,
) -> SpawnSpec {
    let launch = host.attach_launch(&info.id);
    SpawnSpec {
        id: info.id,
        worktree_path: info.worktree_path,
        profile_id: info.profile_id,
        title: info.title,
        program: launch.program,
        args: launch.args,
        env: launch.env,
        clear_env: false,
        run_as: project.remote.as_ref().map(|r| r.target().display()),
        cwd: Some(launch.cwd),
        resumable: true,
        panel: info.panel,
        cols,
        rows,
    }
}

/// Attaches again to a kept-alive remote session after its connection ended.
#[worki_macros::command]
pub async fn reconnect_session(
    state: State<'_, AppState>,
    id: String,
    cols: u16,
    rows: u16,
) -> CmdResult<SessionInfo> {
    let info = session_info(state, &id)?;
    let host = remote_of(state, &info).ok_or("this session can't be reconnected")?;
    let project = project_for(state, &info.worktree_path)?;
    if info.kind == worki_pty::SessionKind::Chat {
        let profile_id = info.profile_id.clone().ok_or("this chat has no agent")?;
        return continue_chat(state, &project, info.worktree_path, profile_id, id).await;
    }
    let (host, exists) = crate::spawn_traced(move || {
        let exists = host.session_exists(&id);
        (host, exists)
    })
    .await
    .map_err(err)?;
    if !exists {
        return Err("The session has ended on the host.".into());
    }
    let info = state
        .sessions
        .spawn(attach_spec(&host, &project, info, cols, rows))
        .map_err(err)?;
    relink(state, &project, &info).await;
    Ok(info)
}

/// Starts the link to worki's MCP server again for a remote session worki attached to again;
/// the agent kept running and finds the same pipes.
pub(super) async fn relink(state: &AppState, project: &Project, info: &SessionInfo) {
    let settings = state.projects.agent_settings().ok();
    let profile = info
        .profile_id
        .as_deref()
        .and_then(|id| settings.as_ref()?.profile(id).cloned());
    let Ok(isolation) = state
        .projects
        .isolation_for_worktree(project, &info.worktree_path)
    else {
        return;
    };
    start_link(
        state,
        project,
        &info.worktree_path,
        &isolation,
        profile.as_ref(),
        &info.id,
    )
    .await;
}

pub(super) fn project_for(state: &AppState, path: &Path) -> CmdResult<Project> {
    state
        .projects
        .list_projects()
        .map_err(err)?
        .into_iter()
        .find(|p| p.contains(path))
        .ok_or_else(|| format!("no project contains {}", path.display()))
}

/// Picks up sessions still running on remote hosts (after worki restarted or lost the
/// connection) and attaches to them. Returns how many were attached.
#[worki_macros::command]
pub async fn restore_remote_sessions(state: State<'_, AppState>) -> CmdResult<usize> {
    let projects: Vec<Project> = state
        .projects
        .list_projects()
        .map_err(err)?
        .into_iter()
        .filter(|p| p.remote.as_ref().is_some_and(|r| r.keep_alive))
        .collect();
    let mut hosts: Vec<SshTarget> = projects
        .iter()
        .filter_map(|p| p.remote.as_ref().map(|r| r.target()))
        .collect();
    hosts.sort_by_key(|t| t.display());
    hosts.dedup();

    let mut attached = 0;
    for target in hosts {
        let host_name = target.display();
        let host = Ssh::new(target.clone(), true);
        let (host, found) = match crate::spawn_traced(move || {
            let found = host.sessions();
            (host, found)
        })
        .await
        {
            Ok((host, Ok(found))) => (host, found),
            Ok((_, Err(e))) => {
                tracing::warn!("listing sessions on {host_name}: {e:#}");
                continue;
            }
            Err(e) => return Err(err(e)),
        };
        let current = state.sessions.list();
        for remote in found {
            if remote.chat
                || current
                    .iter()
                    .any(|s| s.id == remote.id && s.state == SessionState::Running)
            {
                continue;
            }
            let Some(project) = projects.iter().find(|p| {
                p.remote.as_ref().is_some_and(|r| r.target() == target)
                    && p.contains(&remote.worktree)
            }) else {
                continue;
            };
            let info = SessionInfo {
                id: remote.id,
                kind: worki_pty::SessionKind::Terminal,
                worktree_path: remote.worktree,
                profile_id: remote.profile_id,
                title: remote.title,
                run_as: None,
                resumable: true,
                panel: false,
                state: SessionState::Running,
                activity: worki_pty::Activity::Idle,
                attention: None,
                request: None,
                turns_ended: 0,
                outcome: None,
                usage: Vec::new(),
                agent: Default::default(),
                account: None,
                size: None,
                created_at: 0,
                state_since: 0,
            };
            if let Ok(info) = state
                .sessions
                .spawn(attach_spec(&host, project, info, 120, 32))
            {
                relink(state, project, &info).await;
                attached += 1;
            }
        }
    }
    Ok(attached)
}

/// Continues the chat `id`: attaches to its agent when that kept running on the host (see
/// [`run_chat`]), else ends what is left of it there and resumes the conversation. Fails without
/// changing anything when the host can't be reached, so a later try can still attach.
pub(super) async fn continue_chat(
    state: &AppState,
    project: &Project,
    worktree: PathBuf,
    profile_id: String,
    id: String,
) -> CmdResult<SessionInfo> {
    let kept_alive = state
        .projects
        .isolation_for_worktree(project, &worktree)
        .is_ok_and(|isolation| isolation.keeps_sessions_alive());
    if let Some(remote) = project.remote.as_ref().filter(|_| kept_alive) {
        let host = Ssh::new(remote.target(), true);
        let chat = id.clone();
        let (host, running) = crate::spawn_traced(move || {
            let running = chat_journal(&chat)
                .is_file()
                .then(|| host.chat_running(&chat));
            (host, running)
        })
        .await
        .map_err(err)?;
        if running.transpose().map_err(err_chain)? == Some(true) {
            let attached = run_chat(
                state,
                project.id.clone(),
                worktree.clone(),
                profile_id.clone(),
                Some(id.clone()),
                true,
            )
            .await;
            match attached {
                Ok(info) => return Ok(info),
                Err(e) => tracing::warn!("attaching to chat {id}: {e}; resuming it instead"),
            }
        }
        let chat = id.clone();
        crate::spawn_traced(move || end_remote_on(&host, &chat))
            .await
            .map_err(err)?;
    }
    run_chat(
        state,
        project.id.clone(),
        worktree,
        profile_id,
        Some(id),
        false,
    )
    .await
}

/// Ends the session's remote side too, for kept-alive sessions.
pub(crate) fn end_remote(state: &AppState, id: &str) {
    let Some(host) = session_info(state, id)
        .ok()
        .and_then(|info| remote_of(state, &info))
    else {
        return;
    };
    let id = id.to_owned();
    std::thread::spawn(move || end_remote_on(&host, &id));
}

pub(super) fn end_remote_on(host: &Ssh, id: &str) {
    if let Err(e) = host.kill_session(id) {
        tracing::warn!("ending remote session {id}: {e:#}");
    }
    std::fs::remove_file(chat_journal(id)).ok();
}
