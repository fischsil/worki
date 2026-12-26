use std::path::Path;

use worki_isolation::os::native_path_word;
use worki_isolation::ssh::shell_quote;
use worki_isolation::{Isolation, LaunchRequest, SessionMeta};

use crate::model::{AgentProfile, JsonObject};

/// Each agent's home folder, quoted for the shell.
macro_rules! claude_home {
    () => {
        "\"${CLAUDE_CONFIG_DIR:-$HOME/.claude}\""
    };
}
macro_rules! codex_home {
    () => {
        "\"${CODEX_HOME:-$HOME/.codex}\""
    };
}
macro_rules! antigravity_home {
    () => {
        "\"${WORKI_AGY_DIR:-$HOME/.gemini/antigravity-cli}\""
    };
}
macro_rules! grok_home {
    () => {
        "\"${GROK_HOME:-$HOME/.grok}\""
    };
}
macro_rules! opencode_home {
    () => {
        "\"${XDG_DATA_HOME:-$HOME/.local/share}/opencode\""
    };
}

mod commands;
mod history;
mod mcp;
#[cfg(test)]
mod tests;

pub use commands::*;
pub use history::*;
pub use mcp::*;

/// Environment every session gets, regardless of isolation.
pub fn session_env(session_id: &str, worktree: &Path) -> Vec<(String, String)> {
    vec![
        ("TERM".into(), "xterm-256color".into()),
        ("COLORTERM".into(), "truecolor".into()),
        ("TERM_PROGRAM".into(), "worki".into()),
        (
            "LANG".into(),
            std::env::var("LANG").unwrap_or_else(|_| "en_US.UTF-8".into()),
        ),
        ("WORKI_SESSION_ID".into(), session_id.into()),
        (
            "WORKI_WORKTREE_PATH".into(),
            worktree.to_string_lossy().into_owned(),
        ),
    ]
}

/// What Claude Code is started with; Antigravity's terminals take `remote_control` too.
#[derive(Debug, Clone, Default)]
pub struct ClaudeOptions {
    /// Terminals only: a chat turns it on over its protocol.
    pub remote_control: bool,
    /// The session's name, which Remote Control lists it by on claude.ai/code.
    pub name: String,
    /// Settings passed as given, under worki's own: the user's for isolated sessions.
    pub settings: JsonObject,
}

/// An agent profile, or a plain shell for `None`. `exec` hands the PTY to the agent itself.
/// `prompt` is handed to the agent as its first message. With `mcp` the agent gets worki's MCP
/// server, whose link [`mcp_link_command`] has set up for the session.
pub fn session_request(
    profile: Option<&AgentProfile>,
    cwd: &Path,
    env: Vec<(String, String)>,
    session: Option<SessionMeta>,
    claude: &ClaudeOptions,
    prompt: Option<&str>,
    mcp: bool,
) -> LaunchRequest {
    LaunchRequest {
        cwd: cwd.into(),
        command: profile.map(|p| {
            let id = session.as_ref().map(|s| s.id.as_str());
            agent_command(p, id, claude, prompt, mcp)
        }),
        interactive: true,
        stdin: false,
        env,
        session,
    }
}

/// Agents worki can run as a chat, by the JSON protocol they speak.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ChatAgent {
    Claude,
    Codex,
    Antigravity,
    Grok,
    OpenCode,
}

impl ChatAgent {
    pub fn of(profile: &AgentProfile) -> Option<Self> {
        Self::of_executable(profile.executable()?)
    }

    pub fn of_executable(executable: &str) -> Option<Self> {
        match executable {
            "claude" => Some(Self::Claude),
            "codex" => Some(Self::Codex),
            "agy" => Some(Self::Antigravity),
            "grok" => Some(Self::Grok),
            "opencode" => Some(Self::OpenCode),
            _ => None,
        }
    }

    /// The permission mode in which the agent only reads, if its chat enforces one. The others
    /// accept any mode and would still edit files.
    pub fn read_only_mode(self) -> Option<&'static str> {
        match self {
            Self::Claude => Some("plan"),
            Self::Codex | Self::Antigravity | Self::Grok | Self::OpenCode => None,
        }
    }
}

/// Runs the agent without a terminal, talking its JSON protocol over stdin and stdout, in the
/// conversation named `session_id` (resumed once the agent saved it). `None` for agents that
/// can't run as a chat.
pub fn chat_request(
    profile: &AgentProfile,
    cwd: &Path,
    env: Vec<(String, String)>,
    session_id: &str,
    claude: &ClaudeOptions,
    mcp: bool,
    confined: bool,
) -> Option<(ChatAgent, LaunchRequest)> {
    let agent = ChatAgent::of(profile)?;
    let command = match agent {
        ChatAgent::Claude => {
            let settings = if claude.settings.is_empty() {
                String::new()
            } else {
                format!(
                    " --settings {}",
                    shell_quote(&serde_json::Value::from(claude.settings.clone()).to_string())
                )
            };
            let attachments = crate::attachment_files::folder(session_id);
            let (export, mcp_config, prompt) = if mcp {
                (claude_mcp_export(), claude_mcp_config(), chat_prompt(true))
            } else {
                (String::new(), String::new(), chat_prompt(false))
            };
            format!(
                "{export}a={attachments}; mkdir -p \"$a\"; {} exec {}{} -p --input-format stream-json --output-format stream-json --verbose \
--include-partial-messages --replay-user-messages --permission-prompt-tool stdio --add-dir \"$a\" --append-system-prompt {}{settings}{mcp_config} \"$@\"",
                claude_conversation(session_id),
                profile.command,
                claude_name(&claude.name),
                shell_quote(&prompt),
            )
        }
        // Flags in the profile are for Codex's terminal UI; the app server takes its settings
        // from worki over the protocol.
        ChatAgent::Codex => format!(
            "exec {} app-server{}",
            profile.executable().unwrap_or("codex"),
            if mcp {
                codex_mcp_flags(confined)
            } else {
                String::new()
            }
        ),
        ChatAgent::Antigravity => {
            let (executable, flags) = executable_and_flags(profile, "agy");
            let folder = agy_folder(&[("AGENTS.md", &chat_prompt(mcp))]);
            format!("{folder}exec {executable} acp{flags} \"$@\"")
        }
        // Grok takes the chat's instructions over the protocol, with the session.
        ChatAgent::Grok => {
            let (executable, flags) = executable_and_flags(profile, "grok");
            format!("exec {executable} agent{flags} stdio")
        }
        // Flags in the profile are for OpenCode's terminal UI, which `acp` doesn't take.
        ChatAgent::OpenCode => format!(
            "{}exec {} acp",
            opencode_config(&chat_prompt(mcp), false),
            profile.executable().unwrap_or("opencode")
        ),
    };
    Some((
        agent,
        LaunchRequest {
            cwd: cwd.into(),
            command: Some(command),
            interactive: false,
            stdin: true,
            env,
            session: None,
        },
    ))
}

/// The executable `profile` runs, `default` when it has none, and the flags after it.
fn executable_and_flags<'a>(profile: &'a AgentProfile, default: &'a str) -> (&'a str, String) {
    let flags = profile
        .command
        .trim()
        .split_once(char::is_whitespace)
        .map(|(_, f)| format!(" {}", f.trim_start()))
        .unwrap_or_default();
    (profile.executable().unwrap_or(default), flags)
}
