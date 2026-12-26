use std::time::Duration;

use worki_pty::chat::{read_options, AgentOptions};

use super::*;

const TIMEOUT: Duration = Duration::from_secs(30);

#[worki_macros::command]
pub async fn agent_options(
    state: State<'_, AppState>,
    profile_id: String,
) -> CmdResult<AgentOptions> {
    let settings = state.projects.agent_settings().map_err(err)?;
    let profile = settings
        .profile(&profile_id)
        .ok_or_else(|| format!("unknown agent profile {profile_id}"))?;
    let dir = worki_core::paths::data_dir().join("agent-options");
    let id = uuid::Uuid::new_v4().to_string();
    let claude = ClaudeOptions::default();
    let (agent, req) = chat_request(profile, &dir, Vec::new(), &id, &claude, false, false)
        .ok_or_else(|| format!("{} can't run as a chat", profile.name))?;
    let mut protocol = chat_protocol(agent, &id, &dir, &ProtocolOptions::default());
    let cwd = dir.clone();
    let (options, conversation) = blocking(move || {
        std::fs::create_dir_all(&cwd)?;
        let launch = Isolation::None.backend().launch(&req)?;
        read_options(&mut launch.command(), protocol.as_mut(), TIMEOUT)
    })
    .await?;
    crate::runtime::spawn(async move {
        let delete = delete_conversation_command(agent, &id, conversation.as_deref());
        if let Err(e) = run_captured_in(&Isolation::None, captured(dir, delete)).await {
            tracing::warn!("deleting the conversation opened to list {agent:?}'s models: {e}");
        }
    });
    Ok(options)
}
