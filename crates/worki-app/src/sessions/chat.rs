use super::*;

/// Starts an agent as a chat instead of in a terminal. Its output (see `attach_session`) is one
/// chat event as JSON per line. `resume_id` continues a closed chat's conversation.
#[worki_macros::command]
pub async fn spawn_chat_session(
    state: State<'_, AppState>,
    project_id: String,
    worktree_path: PathBuf,
    profile_id: String,
    resume_id: Option<String>,
) -> CmdResult<SessionInfo> {
    if let Some(id) = &resume_id {
        if state.sessions.list().iter().any(|s| &s.id == id) {
            return Err(format!("session {id} is still open"));
        }
    }
    start_chat(state, project_id, worktree_path, profile_id, resume_id).await
}

/// Starts a chat, under `id` when it continues a conversation worki ran before.
pub(crate) async fn start_chat(
    state: &AppState,
    project_id: String,
    worktree_path: PathBuf,
    profile_id: String,
    id: Option<String>,
) -> CmdResult<SessionInfo> {
    run_chat(state, project_id, worktree_path, profile_id, id, false).await
}

/// Starts a chat, or with `reattach` attaches to the kept-alive remote chat `id` whose agent
/// kept running.
#[allow(clippy::too_many_lines)]
pub(super) async fn run_chat(
    state: &AppState,
    project_id: String,
    worktree_path: PathBuf,
    profile_id: String,
    id: Option<String>,
    reattach: bool,
) -> CmdResult<SessionInfo> {
    let resuming = id.is_some();
    let Prepared {
        project,
        profile,
        isolation,
        id,
        title,
        env,
        confined,
        remote_control,
        claude_settings,
        token_name,
        login_dir,
        linked_account,
    } = prepare(state, &project_id, &worktree_path, Some(&profile_id), id).await?;
    let profile = profile.ok_or("pick an agent to chat with")?;
    let claude = ClaudeOptions {
        remote_control,
        name: session_name(&project, &worktree_path),
        settings: claude_settings,
    };
    let account_check = AccountCheck::new(
        Some(&profile),
        &isolation,
        &worktree_path,
        env.clone(),
        token_name,
        login_dir,
    );
    // Signing in with a key changes how agy's ACP server signs in from then on, in the home it
    // runs in: in a container that's the container's own, never the Mac's. An account's login
    // goes first.
    let with_api_key = isolation.is_container()
        && profile.executable() == Some("agy")
        && worki_core::agents::has_gemini_api_key(&env)
        && linked_account.is_none();
    let mcp = start_link(
        state,
        &project,
        &worktree_path,
        &isolation,
        Some(&profile),
        &id,
    )
    .await;
    let (agent, mut req) = chat_request(&profile, &worktree_path, env, &id, &claude, mcp, confined)
        .ok_or_else(|| {
            format!(
                "{} can't run as a chat yet; start it in a terminal",
                profile.name
            )
        })?;
    req.session = Some(SessionMeta {
        id: id.clone(),
        title: title.clone(),
        profile_id: Some(profile_id.clone()),
    });
    let keeps_running = isolation.keeps_sessions_alive();
    let launch = match (reattach, project.remote.as_ref()) {
        (true, Some(remote)) if keeps_running => {
            Ssh::new(remote.target(), true).chat_attach_launch(&id)
        }
        (true, _) => return Err("this chat can't be attached to".into()),
        (false, _) => {
            let backend_isolation = isolation.clone();
            blocking(move || backend_isolation.backend().launch(&req)).await?
        }
    };
    let protocol: Box<dyn ChatProtocol> = match (agent, acp_agent(agent)) {
        (_, Some(acp)) => {
            let mut protocol =
                AcpProtocol::new(acp, isolation.agent_path(&worktree_path).to_string_lossy())
                    .with_rules(chat_prompt(mcp));
            if isolation.is_container() {
                protocol = protocol.in_container();
            }
            if with_api_key {
                protocol = protocol.with_auth("gemini-api-key");
            }
            if mcp {
                protocol = protocol.with_mcp_server(acp_mcp_server(&id));
            }
            Box::new(protocol)
        }
        (ChatAgent::Codex, None) => Box::new(CodexProtocol::new(
            id.clone(),
            CodexOptions {
                developer_instructions: Some(chat_prompt(mcp)),
                confined,
                remote_control,
            },
        )),
        (_, None) => Box::new(ClaudeProtocol::new(id.clone()).with_remote_control(remote_control)),
    };
    let transcript = if resuming && !reattach {
        Some(read_transcript(&isolation, &worktree_path, agent, &id).await)
    } else {
        None
    };
    let info = state
        .sessions
        .spawn_chat(ChatSpec {
            id: id.clone(),
            worktree_path: worktree_path.clone(),
            profile_id: Some(profile_id.clone()),
            title,
            program: launch.program,
            args: launch.args,
            env: launch.env,
            clear_env: launch.clear_env,
            run_as: (isolation != Isolation::None).then(|| isolation.label()),
            cwd: project.remote.is_some().then_some(launch.cwd),
            protocol,
            transcript,
            journal: keeps_running.then(|| chat_journal(&id)),
            reattach,
            on_conversation: acp_agent(agent).map(|_| {
                record_acp_session(agent, isolation.clone(), worktree_path.clone(), id.clone())
            }),
        })
        .map_err(err)?;
    if let Some(check) = account_check {
        check_account(state, &info.id, check);
    }
    let info = show_linked_account(state, info, linked_account);
    let saved = SavedSession {
        id,
        project_id: project.id,
        worktree_path,
        profile_id,
        chat: true,
    };
    if let Err(e) = state.projects.save_session(saved) {
        tracing::warn!("saving session {}: {e:#}", info.id);
    }
    Ok(info)
}

/// Where worki records what it asked of a kept-alive chat's agent, to catch up after a restart.
pub(super) fn chat_journal(id: &str) -> PathBuf {
    worki_core::paths::data_dir()
        .join("chats")
        .join(format!("{}.jsonl", worki_core::paths::slug(id)))
}

/// The command that continues the agent session `id` in the user's own terminal, in the
/// isolation it ran in (see `continue_command`).
#[worki_macros::command]
pub fn session_continue_command(state: State<'_, AppState>, id: String) -> CmdResult<String> {
    let (worktree, profile_id) = match state.sessions.list().into_iter().find(|s| s.id == id) {
        Some(info) => (info.worktree_path, info.profile_id),
        None => {
            let saved = state.projects.saved_sessions().map_err(err)?;
            let s = saved
                .into_iter()
                .find(|s| s.id == id)
                .ok_or_else(|| format!("no session {id}"))?;
            (s.worktree_path, Some(s.profile_id))
        }
    };
    let projects = &state.projects;
    let profile_id = profile_id.ok_or("a shell has no conversation")?;
    let profile = projects
        .agent_settings()
        .map_err(err)?
        .profile(&profile_id)
        .cloned()
        .ok_or_else(|| format!("unknown agent profile {profile_id}"))?;
    let agent = ChatAgent::of(&profile).ok_or_else(|| {
        format!(
            "{} conversations can't be continued outside worki",
            profile.name
        )
    })?;
    let project = projects
        .list_projects()
        .map_err(err)?
        .into_iter()
        .find(|p| p.contains(&worktree))
        .ok_or("the session's project is gone")?;
    let isolation = projects
        .isolation_for_worktree(&project, &worktree)
        .map_err(err)?;
    Ok(continue_command(&isolation, &worktree, agent, &id))
}

/// The ACP agent `agent` is, for those that speak ACP.
pub(crate) fn acp_agent(agent: ChatAgent) -> Option<AcpAgent> {
    match agent {
        ChatAgent::Antigravity => Some(AcpAgent::Antigravity),
        ChatAgent::Grok => Some(AcpAgent::Grok),
        ChatAgent::OpenCode => Some(AcpAgent::OpenCode),
        ChatAgent::Claude | ChatAgent::Codex => None,
    }
}

/// Records the ACP agent's conversation id for chat `id` where it runs, so the chat can continue
/// later.
pub(super) fn record_acp_session(
    agent: ChatAgent,
    isolation: Isolation,
    worktree: PathBuf,
    id: String,
) -> OnConversation {
    Box::new(move |acp_session| {
        let req = captured(
            worktree.clone(),
            record_acp_session_command(agent, &id, acp_session),
        );
        let (isolation, id) = (isolation.clone(), id.clone());
        crate::runtime::spawn(async move {
            if let Err(e) = run_captured_in(&isolation, req).await {
                tracing::warn!("recording the chat session of {id}: {e}");
            }
        });
    })
}

/// Closes and forgets each conversation's session, then deletes what its agent saved, where it
/// ran: one command per worktree. A conversation whose environment is gone can't be reached
/// and stays.
pub(crate) async fn discard_conversations(
    state: &AppState,
    conversations: Vec<worki_core::Conversation>,
) {
    state.close_sessions(|s| conversations.iter().any(|c| c.session_id == s.id));
    let ids: Vec<&str> = conversations
        .iter()
        .map(|c| c.session_id.as_str())
        .collect();
    if let Err(e) = state.projects.forget_sessions(&ids) {
        tracing::warn!("forgetting deleted conversations: {e:#}");
    }
    let Ok(settings) = state.projects.agent_settings() else {
        return;
    };
    let mut by_place: BTreeMap<(&str, &Path), Vec<String>> = BTreeMap::new();
    for c in &conversations {
        if let Some(agent) = settings.profile(&c.profile_id).and_then(ChatAgent::of) {
            by_place
                .entry((&c.project_id, &c.worktree))
                .or_default()
                .push(delete_conversation_command(agent, &c.session_id));
        }
    }
    for ((project_id, worktree), commands) in by_place {
        let isolation = state
            .projects
            .project(project_id)
            .and_then(|p| state.projects.isolation_for_worktree(&p, worktree));
        let result = match isolation {
            Ok(isolation) => run_captured_in(&isolation, captured(worktree, commands.join("; ")))
                .await
                .map(drop),
            Err(e) => Err(format!("{e:#}")),
        };
        if let Err(e) = result {
            tracing::warn!("deleting conversations in {}: {e}", worktree.display());
        }
    }
}

/// The transcript the agent saved for a conversation, read where the agent runs. Empty when
/// there is none or it can't be read; the chat then starts without its earlier messages.
pub(super) async fn read_transcript(
    isolation: &Isolation,
    worktree: &Path,
    agent: ChatAgent,
    id: &str,
) -> String {
    let req = captured(worktree, chat_history_command(agent, id));
    let isolation = isolation.clone();
    let launch = match blocking(move || isolation.backend().launch(&req)).await {
        Ok(launch) => launch,
        Err(e) => {
            tracing::warn!("reading the transcript of {id}: {e}");
            return String::new();
        }
    };
    worki_core::setup::run_captured(launch)
        .await
        .inspect_err(|e| tracing::warn!("reading the transcript of {id}: {e:#}"))
        .unwrap_or_default()
}

/// Something the user attaches: a file worki reads, or an image pasted from the clipboard.
#[derive(serde::Deserialize)]
#[serde(
    tag = "kind",
    rename_all = "camelCase",
    rename_all_fields = "camelCase"
)]
pub enum AttachmentInput {
    File {
        path: PathBuf,
    },
    Image {
        name: String,
        media_type: String,
        data: String,
    },
    Text {
        name: String,
        text: String,
    },
}

#[worki_macros::command]
pub async fn send_chat_message(
    state: State<'_, AppState>,
    id: String,
    text: String,
    attachments: Vec<AttachmentInput>,
) -> CmdResult<()> {
    let attachments = blocking(move || {
        attachments
            .into_iter()
            .map(|a| match a {
                AttachmentInput::File { path } => Attachment::from_path(&path),
                AttachmentInput::Image {
                    name,
                    media_type,
                    data,
                } => Attachment::image(name, media_type, data),
                AttachmentInput::Text { name, text } => Attachment::text(name, text),
            })
            .collect::<anyhow::Result<Vec<_>>>()
    })
    .await?;
    state
        .sessions
        .send_message(&id, &text, &attachments)
        .map_err(err)
}

#[worki_macros::command]
pub fn answer_chat_permission(
    state: State<'_, AppState>,
    id: String,
    request_id: String,
    answer: PermissionAnswer,
) -> CmdResult<()> {
    state
        .sessions
        .answer_permission(&id, &request_id, &answer)
        .map_err(err)
}

#[worki_macros::command]
pub async fn change_chat_setting(
    state: State<'_, AppState>,
    id: String,
    setting: ChatSetting,
) -> CmdResult<()> {
    if setting == ChatSetting::RemoteControl(true) {
        let settings = state.projects.agent_settings().map_err(err)?;
        let is_claude = |s: &SessionInfo| {
            let profile = s.profile_id.as_deref().and_then(|id| settings.profile(id));
            profile.and_then(AgentProfile::executable) == Some("claude")
        };
        let session = state.sessions.list().into_iter().find(|s| s.id == id);
        if let Some(session) = session.filter(is_claude) {
            let path = &session.worktree_path;
            let project = project_for(state, path)?;
            let isolation = state
                .projects
                .isolation_for_worktree(&project, path)
                .map_err(err)?;
            allow_remote_control(&isolation).await;
        }
    }
    state.sessions.change_setting(&id, &setting).map_err(err)
}

/// Failing only means Remote Control may not connect, which the session shows, so it doesn't
/// stop the session from starting.
pub(super) async fn allow_remote_control(isolation: &Isolation) {
    let isolation = isolation.clone();
    if let Err(e) = blocking(move || isolation.allow_remote_control()).await {
        tracing::warn!("allowing Remote Control: {e}");
    }
}

#[worki_macros::command]
pub fn stop_chat_tasks(
    state: State<'_, AppState>,
    id: String,
    task_ids: Vec<String>,
) -> CmdResult<()> {
    state.sessions.stop_tasks(&id, &task_ids).map_err(err)
}

#[worki_macros::command]
pub fn background_chat_commands(state: State<'_, AppState>, id: String) -> CmdResult<()> {
    state.sessions.background(&id).map_err(err)
}

#[worki_macros::command]
pub fn chat_image(state: State<'_, AppState>, id: String, image: usize) -> CmdResult<String> {
    state.sessions.chat_image(&id, image).map_err(err)
}

#[worki_macros::command]
pub async fn chat_image_file(
    state: State<'_, AppState>,
    worktree_path: PathBuf,
    path: PathBuf,
) -> CmdResult<String> {
    state
        .projects
        .image_file(&worktree_path, &path)
        .await
        .map_err(err)
}

#[worki_macros::command]
pub fn interrupt_chat(state: State<'_, AppState>, id: String) -> CmdResult<()> {
    state.sessions.interrupt(&id).map_err(err)
}
