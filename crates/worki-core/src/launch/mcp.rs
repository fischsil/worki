use super::*;

/// How long a caller's MCP client waits for `run_agent`. worki stops a delegate before that
/// ([`DELEGATE_MAX_RUN_SECS`]), so the caller gets worki's answer rather than its own timeout.
pub const MCP_TOOL_TIMEOUT_SECS: u64 = 3600;

/// The longest worki lets a delegated agent run.
pub const DELEGATE_MAX_RUN_SECS: u64 = 3300;

/// Tells an agent that has worki's MCP server to orchestrate the other agents.
pub const ORCHESTRATOR_PROMPT: &str = "Other coding agents (Claude Code, Codex, Antigravity \
`agy`, Grok, OpenCode) are available through the `run_agent` tool of the `worki` MCP server; it runs one on a \
task, in this worktree or another, and returns its final answer. Its sibling `list_projects` names \
the projects and worktrees you can reach: call it whenever a question involves another project. \
Other projects aren't in your environment, so to see or change their code, run an agent there. \
You are the orchestrator: plan the work, split it into self-contained tasks with all the context they need, \
delegate implementation, research and review to the agent that fits, and check what comes back. \
For a task in your own worktree that doesn't need a different agent, use your built-in subagents if you \
have them, not `run_agent` with yourself. Use `run_agent` for a different agent, for another worktree or \
project, or when the user asks for it. \
Keep your own edits to integrating their results and fixing what's left. \
The user's experts, skills that each run with their own agent and settings, run through `run_expert`; \
`list_experts` names them. When the user asks for an expert by name, run it with `run_expert`.";

/// What a chat's agent is told besides its own system prompt.
pub fn chat_prompt(mcp: bool) -> String {
    if mcp {
        format!("{CHAT_PROMPT}\n\n{ORCHESTRATOR_PROMPT}")
    } else {
        CHAT_PROMPT.to_owned()
    }
}

/// The folder in the agent's environment holding the session's two named pipes to worki: `up`
/// carries what the agent's MCP client sends, `down` worki's answers.
pub(super) const MCP_DIR: &str = "\"$HOME/.worki/mcp/$WORKI_SESSION_ID\"";

/// The agent's side of the link: the MCP server the agent starts, joining its stdin and stdout to
/// the session's pipes. The pipes exist only once worki's side runs (see [`mcp_link_command`]);
/// without them it fails rather than writing a plain file. The end of stdin stops the reader of
/// `down` even when the shell itself was killed, as killing a Git Bash program on Windows leaves its
/// children; a reader left behind would take the next server's answers.
pub const MCP_SERVER_COMMAND: &str = "d=\"$HOME/.worki/mcp/$WORKI_SESSION_ID\"; \
[ -p \"$d/up\" ] && [ -p \"$d/down\" ] || { echo 'worki is not connected' >&2; exit 1; }; \
exec 3<&0; cat \"$d/down\" & r=$!; { cat <&3 > \"$d/up\"; kill $r 2>/dev/null; } & wait $r";

/// worki's side of the session's link to its MCP server, run where the agent runs and kept open by
/// worki: makes the pipes (kept for a reconnect), prints `ready`, then passes what the agent sends
/// to its stdout and its stdin to the agent until worki closes it. Holding each pipe open for
/// reading and writing keeps a restarted MCP client from seeing an end or a broken pipe.
pub fn mcp_link_command(session_id: &str) -> String {
    format!(
        "WORKI_SESSION_ID={}; d={MCP_DIR}; mkdir -p \"$d\" && chmod 700 \"$d\" || exit 1; \
for f in up down; do [ -p \"$d/$f\" ] || mkfifo -m 600 \"$d/$f\" || exit 1; done; \
exec 3<>\"$d/up\" 4<>\"$d/down\"; echo ready; cat <&3 & r=$!; \
trap 'kill $r 2>/dev/null' EXIT; trap 'exit 1' HUP INT TERM; cat >&4",
        shell_quote(session_id)
    )
}

/// worki's MCP server as Claude's `--mcp-config` and agy's `mcp_config.json` name it.
pub(super) fn mcp_servers() -> serde_json::Value {
    serde_json::json!({ "worki": { "command": "sh", "args": ["-c", MCP_SERVER_COMMAND] } })
}

/// worki's MCP server for an ACP `session/new`, which passes no environment of its own.
pub fn acp_mcp_server(session_id: &str) -> serde_json::Value {
    serde_json::json!({
        "name": "worki",
        "command": "sh",
        "args": ["-c", MCP_SERVER_COMMAND],
        "env": [{ "name": "WORKI_SESSION_ID", "value": session_id }],
    })
}

pub(super) fn claude_mcp_export() -> String {
    format!("export MCP_TOOL_TIMEOUT={}; ", MCP_TOOL_TIMEOUT_SECS * 1000)
}

pub(super) fn claude_mcp_config() -> String {
    let config = serde_json::json!({ "mcpServers": mcp_servers() });
    format!(" --mcp-config {}", shell_quote(&config.to_string()))
}

/// Codex refuses MCP tools that need approval when it runs without approvals, so a caller that
/// never asks has `run_agent` approved up front; the others ask before each run.
pub(super) fn codex_mcp_flags(approved: bool) -> String {
    codex_mcp_settings(approved)
        .iter()
        .map(|setting| format!(" -c {}", shell_quote(setting)))
        .collect()
}

pub(super) fn codex_mcp_settings(approved: bool) -> Vec<String> {
    let args = toml::Value::Array(vec!["-c".into(), MCP_SERVER_COMMAND.into()]);
    let mut settings = vec![
        "mcp_servers.worki.command=\"sh\"".to_owned(),
        format!("mcp_servers.worki.args={args}"),
        "mcp_servers.worki.env_vars=[\"WORKI_SESSION_ID\"]".to_owned(),
        format!("mcp_servers.worki.tool_timeout_sec={MCP_TOOL_TIMEOUT_SECS}"),
    ];
    if approved {
        settings.push("mcp_servers.worki.default_tools_approval_mode=\"approve\"".to_owned());
    }
    settings
}

pub(super) fn codex_never_asks(command: &str) -> bool {
    let words: Vec<&str> = command.split_whitespace().collect();
    words
        .iter()
        .any(|w| matches!(*w, "--yolo" | "--dangerously-bypass-approvals-and-sandbox"))
        || words
            .windows(2)
            .any(|w| matches!(w[0], "-a" | "--ask-for-approval") && w[1] == "never")
        || words.contains(&"--ask-for-approval=never")
}

const OPENCODE_EDITS_ONLY: &str =
    "OPENCODE_CONFIG_CONTENT='{\"permission\":{\"bash\":\"ask\",\"webfetch\":\"ask\"}}' ";
const OPENCODE_UNCONFIGURED: &str = "OPENCODE_CONFIG_CONTENT='{}' ";

pub fn takes_mcp(profile: &AgentProfile) -> bool {
    ChatAgent::of(profile).is_some()
}

/// Runs `profile`'s agent once on `task` without a terminal, for another agent's `run_agent`:
/// it prints only its final answer. Confined, it may do anything; on the Mac itself only edit
/// files. Closing its stdin stops it: killing `docker exec` or `sbx exec` alone would leave it
/// running. `None` for agents worki can't run that way.
pub fn delegate_request(
    profile: &AgentProfile,
    confined: bool,
    cwd: &Path,
    env: Vec<(String, String)>,
    task: &str,
) -> Option<LaunchRequest> {
    let task = shell_quote(task);
    let agent = ChatAgent::of(profile)?;
    let mode = if confined {
        worki_isolation::BuiltInAgent::of(profile.executable()?)?.skip_permissions
    } else {
        match agent {
            ChatAgent::Claude => "--permission-mode acceptEdits",
            ChatAgent::Codex => "-s workspace-write",
            ChatAgent::Antigravity => "--mode accept-edits",
            ChatAgent::Grok => "--permission-mode acceptEdits",
            ChatAgent::OpenCode => "",
        }
    };
    let with_mode = |command: &str| {
        if command.contains(mode) {
            command.to_owned()
        } else {
            format!("{command} {mode}")
        }
    };
    let (before, agent, after) = match agent {
        ChatAgent::Claude => (
            String::new(),
            format!("{} -p {task}", with_mode(&profile.command)),
            String::new(),
        ),
        // Codex prints its progress too; only the last message is the answer.
        ChatAgent::Codex => (
            "f=$(mktemp) || exit 1; ".to_owned(),
            format!(
                "{} exec {mode} --skip-git-repo-check -o \"$f\" {task} >/dev/null",
                profile.executable().unwrap_or("codex")
            ),
            "[ \"$c\" -eq 0 ] && cat \"$f\"; rm -f \"$f\"; ".to_owned(),
        ),
        ChatAgent::Antigravity | ChatAgent::Grok => (
            String::new(),
            format!("{} -p {task}", with_mode(&profile.command)),
            String::new(),
        ),
        // `opencode run` turns down what would need asking, so on the Mac only bash and the web
        // are made to ask. The delegate sets its own config so it doesn't inherit its caller's.
        ChatAgent::OpenCode => {
            let (executable, flags) = executable_and_flags(profile, "opencode");
            let permission = if confined {
                OPENCODE_UNCONFIGURED
            } else {
                OPENCODE_EDITS_ONLY
            };
            (
                String::new(),
                format!(
                    "{permission}{executable} run --standalone{} {task}",
                    with_mode(&flags)
                ),
                String::new(),
            )
        }
    };
    Some(LaunchRequest {
        cwd: cwd.into(),
        command: Some(format!(
            "exec 3<&0; {before}{agent} </dev/null & p=$!; \
(trap 'kill $r 2>/dev/null; exit' TERM; cat <&3 & r=$!; wait $r; \
kill $p 2>/dev/null; sleep 3; kill -9 $p 2>/dev/null) >/dev/null 2>&1 & w=$!; \
wait $p; c=$?; kill $w 2>/dev/null; {after}exit $c"
        )),
        interactive: false,
        stdin: true,
        env,
        session: None,
    })
}
