use super::*;

/// A command for the user's own terminal that continues Claude Code's conversation `session_id`
/// where it ran: in the worktree, as the agent user, inside the sandbox or container, or on the
/// SSH host, since that's where Claude Code saved it.
pub fn continue_command(
    isolation: &Isolation,
    worktree: &Path,
    agent: ChatAgent,
    session_id: &str,
) -> String {
    let claude = match agent {
        ChatAgent::Claude => format!("claude --resume {}", shell_quote(session_id)),
        ChatAgent::Codex => format!(
            "codex resume \"$(cat {}/{})\"",
            CODEX_SESSIONS,
            shell_quote(session_id)
        ),
        ChatAgent::Antigravity => format!(
            "agy --conversation \"$(cat {}/{})\"",
            ANTIGRAVITY_SESSIONS,
            shell_quote(session_id)
        ),
        ChatAgent::Grok => format!(
            "grok --resume \"$(cat {}/{} 2>/dev/null || printf %s {})\"",
            GROK_SESSIONS,
            shell_quote(session_id),
            shell_quote(session_id)
        ),
        ChatAgent::OpenCode => format!(
            "opencode --standalone --session \"$(cat {}/{})\"",
            OPENCODE_SESSIONS,
            shell_quote(session_id)
        ),
    };
    let dir = shell_quote(&isolation.agent_path(worktree).to_string_lossy());
    let in_dir = format!("cd {dir} && {claude}");
    match isolation {
        Isolation::None => in_dir,
        Isolation::MacUser { .. } => {
            let req = LaunchRequest {
                cwd: worktree.to_path_buf(),
                command: Some(in_dir.clone()),
                interactive: true,
                stdin: false,
                env: vec![],
                session: None,
            };
            match isolation.backend().launch(&req) {
                Ok(l) => std::iter::once(l.program)
                    .chain(l.args)
                    .map(|a| shell_quote(&a))
                    .collect::<Vec<_>>()
                    .join(" "),
                Err(e) => format!("echo {} >&2; false", shell_quote(&e.to_string())),
            }
        }
        Isolation::DockerSandbox { .. }
        | Isolation::Docker { .. }
        | Isolation::Podman { .. }
        | Isolation::AppleContainer { .. } => {
            let engine = match isolation {
                Isolation::DockerSandbox { .. } => "sbx",
                Isolation::Docker { .. } => "docker",
                Isolation::AppleContainer { .. } => "container",
                _ => "podman",
            };
            format!(
                "{engine} exec -it -w {dir} -e IS_SANDBOX=1 {} bash -lc {}",
                worki_isolation::sandbox_name(worktree),
                shell_quote(&claude)
            )
        }
        Isolation::Ssh {
            host, user, port, ..
        } => {
            let port = port.map(|p| format!(" -p {p}")).unwrap_or_default();
            let target = match user {
                Some(user) => format!("{user}@{host}"),
                None => host.clone(),
            };
            format!(
                "ssh -t{port} {} {}",
                shell_quote(&target),
                shell_quote(&in_dir)
            )
        }
    }
}

/// Prints the transcript the agent saved for the conversation `session_id` (nothing when it has
/// none), run where the agent runs so it finds the agent's own files.
pub fn chat_history_command(agent: ChatAgent, session_id: &str) -> String {
    match agent {
        ChatAgent::Claude => format!(
            "cat \"${{CLAUDE_CONFIG_DIR:-$HOME/.claude}}\"/projects/*/{}.jsonl 2>/dev/null; true",
            shell_quote(session_id)
        ),
        ChatAgent::Codex => format!(
            "cat {}/{} 2>/dev/null; true",
            CODEX_SESSIONS,
            shell_quote(session_id)
        ),
        ChatAgent::Antigravity | ChatAgent::Grok | ChatAgent::OpenCode => format!(
            "cat {}/{} 2>/dev/null; true",
            acp_sessions(agent),
            shell_quote(session_id)
        ),
    }
}

/// Deletes what the agent saved for the conversation `session_id`, run where the agent runs.
/// Search indexes the agents keep beside it are left alone. `agent_id` is the agent's own id for
/// the conversation, when worki has it rather than recorded it.
pub fn delete_conversation_command(
    agent: ChatAgent,
    session_id: &str,
    agent_id: Option<&str>,
) -> String {
    if !is_plain_id(session_id) {
        return "true".into();
    }
    let id = shell_quote(session_id);
    let agent_id = agent_id.map_or_else(|| "\"$(cat \"$f\" 2>/dev/null)\"".into(), shell_quote);
    let pointed = |sessions: &str, delete: &str| {
        format!(
            "f={sessions}/{id}; t={agent_id}; \
             case \"$t\" in ''|*[!A-Za-z0-9_-]*) ;; *) {delete} ;; esac; rm -f \"$f\"; true"
        )
    };
    let conversation = match agent {
        ChatAgent::Claude => format!(
            "d={}; rm -rf \"$d\"/projects/*/{id}.jsonl \"$d\"/projects/*/{id} \
             \"$d\"/file-history/{id} \"$d\"/session-env/{id} \"$d\"/todos/{id}-*; true",
            claude_home!()
        ),
        ChatAgent::Codex => pointed(
            CODEX_SESSIONS,
            concat!(
                "rm -f ",
                codex_home!(),
                "/sessions/*/*/*/rollout-*-\"$t\".jsonl"
            ),
        ),
        ChatAgent::Antigravity => pointed(
            ANTIGRAVITY_SESSIONS,
            concat!(
                "d=",
                antigravity_home!(),
                "; rm -rf \"$d\"/conversations/\"$t\".db* \"$d\"/brain/\"$t\""
            ),
        ),
        ChatAgent::Grok => pointed(
            GROK_SESSIONS,
            concat!("rm -rf ", grok_home!(), "/sessions/*/\"$t\""),
        ),
        ChatAgent::OpenCode => pointed(
            OPENCODE_SESSIONS,
            "opencode session delete --standalone \"$t\" >/dev/null 2>&1",
        ),
    };
    let attachments = crate::attachment_files::folder(session_id);
    format!("{conversation}; rm -rf {attachments}; true")
}

/// Guards the globs in [`delete_conversation_command`]: an empty or odd id must never widen one.
pub(super) fn is_plain_id(id: &str) -> bool {
    !id.is_empty() && id.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-')
}

/// Records the ACP agent's id for the conversation behind worki chat `session_id`, where it runs:
/// worki can't choose that id the way it does Claude's (see [`chat_history_command`]).
pub fn record_acp_session_command(agent: ChatAgent, session_id: &str, acp_session: &str) -> String {
    let sessions = acp_sessions(agent);
    format!(
        "mkdir -p {sessions} && printf '%s' {} > {sessions}/{}",
        shell_quote(acp_session),
        shell_quote(session_id)
    )
}

/// Where the Codex thread of each worki session is recorded (by worki's chat, or by the
/// `notify` program in a terminal), named by the worki session id.
pub(super) const CODEX_SESSIONS: &str = concat!(codex_home!(), "/worki-sessions");

/// Where the Antigravity conversation of each worki chat is recorded, named by the worki session id.
pub(super) const ANTIGRAVITY_SESSIONS: &str = concat!(antigravity_home!(), "/worki-sessions");

/// Where the Grok conversation of each worki chat is recorded, named by the worki session id.
pub(super) const GROK_SESSIONS: &str = concat!(grok_home!(), "/worki-sessions");

/// Where the OpenCode session of each worki chat is recorded, named by the worki session id.
pub(super) const OPENCODE_SESSIONS: &str = concat!(opencode_home!(), "/worki-sessions");

pub(super) fn acp_sessions(agent: ChatAgent) -> &'static str {
    match agent {
        ChatAgent::Grok => GROK_SESSIONS,
        ChatAgent::OpenCode => OPENCODE_SESSIONS,
        ChatAgent::Antigravity | ChatAgent::Claude | ChatAgent::Codex => ANTIGRAVITY_SESSIONS,
    }
}
