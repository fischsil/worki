use std::path::Path;

use worki_isolation::ssh::shell_quote;
use worki_isolation::{Isolation, LaunchRequest, SessionMeta};

use crate::model::{AgentProfile, JsonObject};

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
            _ => None,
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
            let (export, mcp_config, prompt) = if mcp {
                (claude_mcp_export(), claude_mcp_config(), chat_prompt(true))
            } else {
                (String::new(), String::new(), chat_prompt(false))
            };
            format!(
                "{export}{} exec {}{} -p --input-format stream-json --output-format stream-json --verbose \
--include-partial-messages --replay-user-messages --permission-prompt-tool stdio --append-system-prompt {}{settings}{mcp_config} \"$@\"",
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
        ChatAgent::Antigravity | ChatAgent::Grok => format!(
            "cat {}/{} 2>/dev/null; true",
            acp_sessions(agent),
            shell_quote(session_id)
        ),
    }
}

/// Deletes what the agent saved for the conversation `session_id`, run where the agent runs.
/// Search indexes the agents keep beside it are left alone.
pub fn delete_conversation_command(agent: ChatAgent, session_id: &str) -> String {
    if !is_plain_id(session_id) {
        return "true".into();
    }
    let id = shell_quote(session_id);
    let pointed = |sessions: &str, delete: &str| {
        format!(
            "f={sessions}/{id}; t=\"$(cat \"$f\" 2>/dev/null)\"; \
             case \"$t\" in ''|*[!A-Za-z0-9-]*) ;; *) {delete} ;; esac; rm -f \"$f\"; true"
        )
    };
    match agent {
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
                "; rm -rf \"$d\"/conversations/\"$t\".db \"$d\"/brain/\"$t\""
            ),
        ),
        ChatAgent::Grok => pointed(
            GROK_SESSIONS,
            concat!("rm -rf ", grok_home!(), "/sessions/*/\"$t\""),
        ),
    }
}

/// Guards the globs in [`delete_conversation_command`]: an empty or odd id must never widen one.
fn is_plain_id(id: &str) -> bool {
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
const CODEX_SESSIONS: &str = concat!(codex_home!(), "/worki-sessions");

/// Where the Antigravity conversation of each worki chat is recorded, named by the worki session id.
const ANTIGRAVITY_SESSIONS: &str = concat!(antigravity_home!(), "/worki-sessions");

/// Where the Grok conversation of each worki chat is recorded, named by the worki session id.
const GROK_SESSIONS: &str = concat!(grok_home!(), "/worki-sessions");

fn acp_sessions(agent: ChatAgent) -> &'static str {
    match agent {
        ChatAgent::Grok => GROK_SESSIONS,
        ChatAgent::Antigravity | ChatAgent::Claude | ChatAgent::Codex => ANTIGRAVITY_SESSIONS,
    }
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

/// Tells a chat agent what worki's chat view can show, and how to make it fit in.
pub const CHAT_PROMPT: &str =
    "You are running in worki's chat view. It renders Markdown and draws \
visuals from these code blocks; use one when it makes something clearer, not as decoration.
- ```mermaid for flowcharts, sequence, state and class diagrams. Keep labels short; worki \
styles the diagram to match its theme.
- ```html for charts, dashboards, comparisons or anything interactive: a self-contained \
fragment (no <html> or <head>) with inline <style> and <script>; scripts may load libraries \
from cdn.jsdelivr.net or cdnjs.cloudflare.com. It runs in a sandboxed frame that already sets \
the font and these CSS variables for worki's light or dark theme: --fg, --muted, --faint, --line, \
--panel, --elevated, --hover, --accent, --added, --removed, --warn. Use them instead of fixed \
colors, keep the background transparent, and use rounded corners and generous spacing.
- ```svg for static drawings: give it a viewBox, rounded shapes, 13-14px system-ui text and a \
light palette (it is shown on white).";

/// Writes commit messages and pull requests when the user hasn't set their own command.
/// Without tools, MCP servers or skills: everything the writer needs is in the prompt, and
/// Claude Code starts seconds sooner without them.
pub const DEFAULT_WRITER_COMMAND: &str = "claude --model haiku {fork} --no-session-persistence \
--tools \"\" --strict-mcp-config --disable-slash-commands -p {prompt}";

/// Shell code running the user's writer `template` once without a terminal: `{prompt}` becomes
/// the prompt in `$WORKI_PROMPT`, and `{fork}` becomes `--resume <fork> --fork-session` once
/// Claude has saved that session's conversation, and nothing otherwise.
pub fn writer_command(template: &str, fork: Option<&str>) -> String {
    let prelude = match fork {
        Some(fork) => {
            let fork = shell_quote(fork);
            format!(
                "if {}; then set -- --resume {fork} --fork-session; else set --; fi;",
                claude_saved(&fork)
            )
        }
        None => "set --;".into(),
    };
    let command = template
        .replace("{fork}", "\"$@\"")
        .replace("{prompt}", "\"$WORKI_PROMPT\"");
    format!("{prelude} exec {command}")
}

fn agent_command(
    profile: &AgentProfile,
    session_id: Option<&str>,
    claude: &ClaudeOptions,
    prompt: Option<&str>,
    mcp: bool,
) -> String {
    let prompt = prompt
        .filter(|p| !p.trim().is_empty())
        .map(|p| format!(" {}", shell_quote(p)))
        .unwrap_or_default();
    match profile.executable() {
        Some("claude") => claude_command(profile, session_id, claude, &prompt, mcp),
        Some("codex") => codex_command(profile, session_id, &prompt, mcp),
        Some("agy") => agy_command(profile, claude.remote_control, &prompt, mcp),
        Some("grok") => grok_command(profile, session_id, &prompt),
        _ => format!("exec {}{prompt}", profile.command),
    }
}

/// agy takes instructions, and in its terminal MCP servers, only from files, so worki writes them
/// into a folder of the session's own rather than into the user's `~/.gemini`. Sets the
/// positional arguments to the flags that add it to agy's workspace.
fn agy_folder(files: &[(&str, &str)]) -> String {
    let writes: String = files
        .iter()
        .map(|(name, text)| {
            format!(
                " && printf '%s\\n' {} > \"$d/.agents/{name}\"",
                shell_quote(text)
            )
        })
        .collect();
    format!(
        "d={MCP_DIR}/agy; if mkdir -p \"$d/.agents\"{writes}; \
then set -- --add-dir \"$d\"; else set --; fi; "
    )
}

/// Names Grok's conversation after the worki session, like Claude's: starting the session again
/// resumes it once Grok has saved it. Grok's terminal takes MCP servers only from config files,
/// so it runs without worki's.
fn grok_command(profile: &AgentProfile, session_id: Option<&str>, prompt: &str) -> String {
    let (conversation, args) = match session_id {
        Some(id) => {
            let id = shell_quote(id);
            let conversation = format!(
                "if ls -d \"${{GROK_HOME:-$HOME/.grok}}\"/sessions/*/{id} >/dev/null 2>&1; \
then set -- --resume {id}; else set -- --session-id {id}; fi; "
            );
            (conversation, " \"$@\"")
        }
        None => (String::new(), ""),
    };
    format!("{conversation}exec {}{args}{prompt}", profile.command)
}

fn agy_command(profile: &AgentProfile, remote_control: bool, prompt: &str, mcp: bool) -> String {
    let remote = if remote_control {
        " --remote-control"
    } else {
        ""
    };
    let command = format!("{}{remote}", profile.command);
    if !mcp {
        return format!("exec {command}{prompt}");
    }
    let config = serde_json::json!({ "mcpServers": mcp_servers() }).to_string();
    let folder = agy_folder(&[
        ("mcp_config.json", &config),
        ("AGENTS.md", ORCHESTRATOR_PROMPT),
    ]);
    format!("{folder}exec {command} \"$@\"{prompt}")
}

/// How long a caller's MCP client waits for `run_agent`. worki stops a delegate before that
/// ([`DELEGATE_MAX_RUN_SECS`]), so the caller gets worki's answer rather than its own timeout.
pub const MCP_TOOL_TIMEOUT_SECS: u64 = 3600;

/// The longest worki lets a delegated agent run.
pub const DELEGATE_MAX_RUN_SECS: u64 = 3300;

/// Tells an agent that has worki's MCP server to orchestrate the other agents.
pub const ORCHESTRATOR_PROMPT: &str = "Other coding agents (Claude Code, Codex, Antigravity \
`agy`, Grok) are available through the `run_agent` tool of the `worki` MCP server; it runs one on a \
task, in this worktree or another, and returns its final answer. Its sibling `list_projects` names \
the projects and worktrees you can reach: call it whenever a question involves another project. \
Other projects aren't in your environment, so to see or change their code, run an agent there. \
You are the orchestrator: plan the work, split it into self-contained tasks with all the context they need, \
delegate implementation, research and review to the agent that fits, and check what comes back. \
Keep your own edits to integrating their results and fixing what's left.";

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
const MCP_DIR: &str = "\"$HOME/.worki/mcp/$WORKI_SESSION_ID\"";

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
fn mcp_servers() -> serde_json::Value {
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

fn claude_mcp_export() -> String {
    format!("export MCP_TOOL_TIMEOUT={}; ", MCP_TOOL_TIMEOUT_SECS * 1000)
}

fn claude_mcp_config() -> String {
    let config = serde_json::json!({ "mcpServers": mcp_servers() });
    format!(" --mcp-config {}", shell_quote(&config.to_string()))
}

/// Codex refuses MCP tools that need approval when it runs without approvals, so a caller that
/// never asks has `run_agent` approved up front; the others ask before each run.
fn codex_mcp_flags(approved: bool) -> String {
    codex_mcp_settings(approved)
        .iter()
        .map(|setting| format!(" -c {}", shell_quote(setting)))
        .collect()
}

fn codex_mcp_settings(approved: bool) -> Vec<String> {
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

fn codex_never_asks(command: &str) -> bool {
    let words: Vec<&str> = command.split_whitespace().collect();
    words
        .iter()
        .any(|w| matches!(*w, "--yolo" | "--dangerously-bypass-approvals-and-sandbox"))
        || words
            .windows(2)
            .any(|w| matches!(w[0], "-a" | "--ask-for-approval") && w[1] == "never")
        || words.contains(&"--ask-for-approval=never")
}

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

/// Agents whose conversation continues when a saved session starts again.
pub fn resumes(profile: &AgentProfile) -> bool {
    matches!(
        ChatAgent::of(profile),
        Some(ChatAgent::Claude | ChatAgent::Codex | ChatAgent::Grok)
    )
}

/// Claude runs hooks without a controlling terminal, so the shell records the session's terminal
/// device first and the hooks write there.
fn claude_command(
    profile: &AgentProfile,
    session_id: Option<&str>,
    claude: &ClaudeOptions,
    prompt: &str,
    mcp: bool,
) -> String {
    let hooks = shell_quote(&claude_settings(claude));
    let name = claude_name(&claude.name);
    let (conversation, args) = match session_id {
        Some(id) => (format!("{} ", claude_conversation(id)), " \"$@\""),
        None => (String::new(), ""),
    };
    let (export, mcp_flags) = if mcp {
        (
            claude_mcp_export(),
            format!(
                "{} --append-system-prompt {}",
                claude_mcp_config(),
                shell_quote(ORCHESTRATOR_PROMPT)
            ),
        )
    } else {
        (String::new(), String::new())
    };
    format!(
        "export WORKI_TTY=\"$(tty)\"; {export}{conversation}exec {}{name} --settings {hooks}{mcp_flags}{args}{prompt}",
        profile.command
    )
}

fn claude_name(name: &str) -> String {
    if name.is_empty() {
        String::new()
    } else {
        format!(" --name {}", shell_quote(name))
    }
}

fn codex_command(
    profile: &AgentProfile,
    session_id: Option<&str>,
    prompt: &str,
    mcp: bool,
) -> String {
    let resume = session_id
        .map(|id| {
            format!(
                "f=\"$WORKI_CODEX_SESSIONS\"/{}; if [ -s \"$f\" ]; then set -- resume \"$(cat \"$f\")\"; else set --; fi; ",
                shell_quote(id)
            )
        })
        .unwrap_or_default();
    let mcp_flags = if mcp {
        let instructions = toml::Value::String(ORCHESTRATOR_PROMPT.into());
        format!(
            "{} -c {}",
            codex_mcp_flags(codex_never_asks(&profile.command)),
            shell_quote(&format!("developer_instructions={instructions}"))
        )
    } else {
        String::new()
    };
    format!(
        "export WORKI_TTY=\"$(tty)\" WORKI_CODEX_SESSIONS={CODEX_SESSIONS}; \
{resume}exec {} \"$@\" -c {}{mcp_flags}{prompt}",
        profile.command,
        shell_quote(&codex_notify_setting())
    )
}

fn codex_notify_setting() -> String {
    format!(
        "notify=[\"sh\",\"-c\",{},\"worki\"]",
        toml::Value::String(CODEX_NOTIFY.into())
    )
}

/// Codex's `notify` program, called with a JSON payload after each turn and when it waits for an
/// approval: it records the conversation (`thread-id`) for resuming and tells worki the agent
/// needs the user, as a notification since Codex reports no start of work. Codex quotes the
/// payload by the native rules, which Git Bash on Windows misreads, so it reads no quotes: the
/// id is the first word of letters, digits and `-` after `thread-id`. A payload without spaces
/// goes unquoted, and Git Bash drops it as a `{a,b}` pattern that names no file.
const CODEX_NOTIFY: &str = r#"p="$*"
id=${p#*thread-id}
[ "$id" = "$p" ] && id=
id=${id#"${id%%[0-9A-Za-z]*}"}
id=${id%%[!0-9A-Za-z-]*}
if [ -n "$id" ] && [ -n "$WORKI_SESSION_ID" ]; then
  { [ -d "$WORKI_CODEX_SESSIONS" ] || mkdir -p "$WORKI_CODEX_SESSIONS"; } && printf '%s' "$id" > "$WORKI_CODEX_SESSIONS/$WORKI_SESSION_ID"
fi
case "$p" in
  *approval-requested*) m="Codex needs your approval" ;;
  *plan-mode-prompt*) m="Codex has a plan for you" ;;
  *agent-turn-complete*) m="Codex finished" ;;
  *) exit 0 ;;
esac
[ -n "$WORKI_TTY" ] || exit 0
if [ -n "$TMUX" ]; then printf '\033Ptmux;\033\033]777;notify;Codex;%s\007\033\\' "$m"; else printf '\033]777;notify;Codex;%s\007' "$m"; fi > "$WORKI_TTY" 2>/dev/null
exit 0"#;

/// Names Claude's conversation after the worki session, so starting the session again (after
/// worki restarted) resumes it once Claude has saved a transcript for it.
fn claude_conversation(id: &str) -> String {
    let id = shell_quote(id);
    format!(
        "if {}; then set -- --resume {id}; else set -- --session-id {id}; fi;",
        claude_saved(&id)
    )
}

/// Shell test for a saved Claude transcript; `id` is already shell-quoted.
fn claude_saved(id: &str) -> String {
    format!("ls \"${{CLAUDE_CONFIG_DIR:-$HOME/.claude}}\"/projects/*/{id}.jsonl >/dev/null 2>&1")
}

fn merge_json(base: &mut serde_json::Value, over: serde_json::Value) {
    match (base, over) {
        (serde_json::Value::Object(base), serde_json::Value::Object(over)) => {
            for (key, value) in over {
                merge_json(base.entry(key).or_insert(serde_json::Value::Null), value);
            }
        }
        (base, over) => *base = over,
    }
}

/// Extra Claude Code settings (passed with `--settings`, so the user's own settings files stay
/// untouched) whose hooks print worki's status marker to the session's terminal (`$WORKI_TTY`),
/// where the PTY reader picks it up. Going through the terminal works the same for every
/// isolation: as the user, as an agent user, inside a sandbox. Inside tmux (kept-alive remote
/// sessions) the marker is wrapped so tmux passes it through.
fn claude_settings(claude: &ClaudeOptions) -> String {
    // `$s` holds the state; the marker is wrapped for tmux when the session runs inside it.
    let print = "[ -n \"$WORKI_TTY\" ] && { if [ -n \"$TMUX\" ]; then printf '\\033Ptmux;\\033\\033]777;worki;%s\\007\\033\\\\' \"$s\"; else printf '\\033]777;worki;%s\\007' \"$s\"; fi; } > \"$WORKI_TTY\" 2>/dev/null || true";
    let hook = |command: String| serde_json::json!({ "type": "command", "command": command });
    let marker =
        |state: &str| serde_json::json!([{ "hooks": [hook(format!("s={state}; {print}"))] }]);
    // A question to the user arrives as a tool call; it waits for an answer rather than working.
    let before_tool = serde_json::json!([{ "hooks": [hook(format!(
        "s=working; grep -q '\"tool_name\" *: *\"AskUserQuestion\"' && s=waiting; {print}"
    ))] }]);
    let mut stop = marker("waiting");
    stop[0]["hooks"]
        .as_array_mut()
        .expect("marker hooks")
        .push(hook(USAGE_HOOK.into()));
    // The permission mode only reaches hooks; prompt and tool hooks pass it on before working.
    let with_mode = serde_json::json!([{ "hooks": [hook(format!(
        "m=$(sed -n 's/.*\"permission_mode\" *: *\"\\([^\"]*\\)\".*/\\1/p' | head -n 1); [ -n \"$m\" ] && s=\"mode;$m\" && {{ {print}; }}; s=working; {print}"
    ))] }]);
    let mut settings = serde_json::Value::from(claude.settings.clone());
    merge_json(
        &mut settings,
        serde_json::json!({ "hooks": {
        "UserPromptSubmit": with_mode.clone(),
        "PreToolUse": before_tool,
        // Fires as the permission prompt appears; Notification only follows about 6 s later.
        "PermissionRequest": marker("waiting"),
        "PostToolUse": with_mode,
        "Stop": stop,
        "Notification": marker("waiting"),
    }, "statusLine": { "type": "command", "command": STATUS_LINE }}),
    );
    if claude.remote_control {
        settings["remoteControlAtStartup"] = true.into();
    }
    settings.to_string()
}

/// Claude's status line: reports model, effort, context and the like as a `state` marker, then
/// shows the user's own status line from their Claude settings, if they have one. Plain awk, so
/// it runs wherever the agent does.
const STATUS_LINE: &str = r#"in=$(cat); st=$(printf '%s' "$in" | awk 'BEGIN { RS = "\001" }
function grab(re, key,  v) { if (!match($0, re)) return ""; v = substr($0, RSTART, RLENGTH); sub("^.*\"" key "\" *: *", "", v); gsub(/[";\007\033]/, "", v); return v }
{ printf "model=%s;effort=%s;fast=%s;thinking=%s;context=%s;contextSize=%s;cost=%s;style=%s;version=%s",
  grab("\"model\" *: *[{][^}]*\"display_name\" *: *\"[^\"]*\"", "display_name"),
  grab("\"effort\" *: *[{][^}]*\"level\" *: *\"[^\"]*\"", "level"),
  grab("\"fast_mode\" *: *[a-z]+", "fast_mode"),
  grab("\"thinking\" *: *[{][^}]*\"enabled\" *: *[a-z]+", "enabled"),
  grab("\"used_percentage\" *: *[0-9.]+", "used_percentage"),
  grab("\"context_window_size\" *: *[0-9]+", "context_window_size"),
  grab("\"total_cost_usd\" *: *[0-9.]+", "total_cost_usd"),
  grab("\"output_style\" *: *[{][^}]*\"name\" *: *\"[^\"]*\"", "name"),
  grab("\"version\" *: *\"[^\"]*\"", "version") }'); [ -n "$WORKI_TTY" ] && { if [ -n "$TMUX" ]; then printf '\033Ptmux;\033\033]777;worki;state;%s\007\033\\' "$st"; else printf '\033]777;worki;state;%s\007' "$st"; fi; } > "$WORKI_TTY" 2>/dev/null; c=$(awk 'f && /"command" *:/ || /"statusLine"/ && /"command" *:/ { sub(/.*"command" *: *"/, ""); sub(/" *,? *}?,? *$/, ""); gsub(/\\"/, "\""); print; exit } /"statusLine"/ { f = 1 }' "${CLAUDE_CONFIG_DIR:-$HOME/.claude}/settings.json" 2>/dev/null); [ -n "$c" ] && printf '%s' "$in" | sh -c "$c"; true"#;

/// Adds up the token usage in the conversation's transcript (path from the hook's JSON input)
/// per model and prints it as a `usage` marker. A message is written as several transcript lines
/// repeating its usage, so each message id counts once. Plain sed and awk, so it runs wherever
/// the agent does.
const USAGE_HOOK: &str = r#"t=$(sed -n 's/.*"transcript_path" *: *"\([^"]*\)".*/\1/p' | head -n 1); [ -n "$WORKI_TTY" ] && [ -f "$t" ] && u=$(awk '
function num(k,  r) { if (match($0, "\"" k "\":[0-9]+")) { r = substr($0, RSTART, RLENGTH); sub(/.*:/, "", r); return r + 0 } return 0 }
/"type":"assistant"/ && /"usage":/ {
  id = ""; if (match($0, /"id":"msg_[^"]*"/)) id = substr($0, RSTART, RLENGTH)
  if (id != "") { if (id in seen) next; seen[id] = 1 }
  m = ""; if (match($0, /"model":"[^"]*"/)) m = substr($0, RSTART + 9, RLENGTH - 10)
  if (m == "" || m ~ /[<:,;]/) next
  i[m] += num("input_tokens"); o[m] += num("output_tokens"); w[m] += num("cache_creation_input_tokens")
  r[m] += num("cache_read_input_tokens"); h[m] += num("ephemeral_1h_input_tokens")
}
END { s = ""; for (m in o) s = s (s == "" ? "" : ",") m ":" i[m] ":" o[m] ":" w[m] ":" r[m] ":" h[m]; printf "%s", s }' "$t") && [ -n "$u" ] && { if [ -n "$TMUX" ]; then printf '\033Ptmux;\033\033]777;worki;usage;%s\007\033\\' "$u"; else printf '\033]777;worki;usage;%s\007' "$u"; fi; } > "$WORKI_TTY" 2>/dev/null || true"#;

#[cfg(test)]
mod tests {
    #[test]
    fn writer_command_forks_a_saved_conversation() {
        let home = tempfile::tempdir().unwrap();
        let run = |template: &str, fork: Option<&str>| {
            let command =
                super::writer_command(template, fork).replacen("exec claude", "printf '%s|'", 1);
            let out = sh_c(&command)
                .env("HOME", home.path())
                .env_remove("CLAUDE_CONFIG_DIR")
                .env("WORKI_PROMPT", "say hi")
                .output()
                .unwrap();
            String::from_utf8(out.stdout).unwrap()
        };
        let default = super::DEFAULT_WRITER_COMMAND;
        let lean = "--tools||--strict-mcp-config|--disable-slash-commands";
        let fresh = format!("--model|haiku|--no-session-persistence|{lean}|-p|say hi|");
        assert_eq!(run(default, None), fresh);
        assert_eq!(run(default, Some("abc")), fresh);
        let project = home.path().join(".claude/projects/-w");
        std::fs::create_dir_all(&project).unwrap();
        std::fs::write(project.join("abc.jsonl"), "").unwrap();
        assert_eq!(
            run(default, Some("abc")),
            format!("--model|haiku|--resume|abc|--fork-session|--no-session-persistence|{lean}|-p|say hi|")
        );
        assert_eq!(run("claude -p {prompt}", Some("abc")), "-p|say hi|");
    }

    #[test]
    fn usage_hook_sums_the_transcript_per_model() {
        let dir = tempfile::tempdir().unwrap();
        let transcript = dir.path().join("t.jsonl");
        let line = |id: &str, model: &str, out: u32| {
            format!(
                r#"{{"type":"assistant","message":{{"id":"{id}","model":"{model}","usage":{{"input_tokens":3,"cache_creation_input_tokens":100,"cache_read_input_tokens":1000,"cache_creation":{{"ephemeral_5m_input_tokens":60,"ephemeral_1h_input_tokens":40}},"output_tokens":{out}}}}}}}"#
            )
        };
        std::fs::write(
            &transcript,
            [
                r#"{"type":"user","message":{"content":"hi"}}"#.to_owned(),
                line("msg_1", "claude-opus-5-5", 50),
                line("msg_1", "claude-opus-5-5", 50),
                line("msg_2", "claude-opus-5-5", 7),
                line("msg_3", "<synthetic>", 0),
            ]
            .join("\n"),
        )
        .unwrap();
        let mut child = sh_c(&USAGE_HOOK.replace("> \"$WORKI_TTY\"", ""))
            .env("WORKI_TTY", "/dev/ttys-test")
            .env_remove("TMUX")
            .stdin(std::process::Stdio::piped())
            .stdout(std::process::Stdio::piped())
            .spawn()
            .unwrap();
        use std::io::Write;
        write!(
            child.stdin.take().unwrap(),
            r#"{{"session_id":"s","transcript_path":"{}","hook_event_name":"Stop"}}"#,
            transcript.display()
        )
        .unwrap();
        let out = child.wait_with_output().unwrap();
        assert_eq!(
            String::from_utf8_lossy(&out.stdout),
            "\x1b]777;worki;usage;claude-opus-5-5:6:57:200:2000:80\x07"
        );
    }

    #[test]
    fn prompt_hook_reports_the_permission_mode() {
        let settings: serde_json::Value =
            serde_json::from_str(&claude_settings(&ClaudeOptions::default())).unwrap();
        let command = settings["hooks"]["UserPromptSubmit"][0]["hooks"][0]["command"]
            .as_str()
            .unwrap();
        let mut child = sh_c(&command.replace("> \"$WORKI_TTY\"", ""))
            .env("WORKI_TTY", "/dev/ttys-test")
            .env_remove("TMUX")
            .stdin(std::process::Stdio::piped())
            .stdout(std::process::Stdio::piped())
            .spawn()
            .unwrap();
        use std::io::Write;
        child
            .stdin
            .take()
            .unwrap()
            .write_all(br#"{"session_id":"s","permission_mode":"acceptEdits","prompt":"hi"}"#)
            .unwrap();
        assert_eq!(
            child.wait_with_output().unwrap().stdout,
            b"\x1b]777;worki;mode;acceptEdits\x07\x1b]777;worki;working\x07"
        );
    }

    #[test]
    fn status_line_reports_the_state_and_runs_the_users_status_line() {
        let dir = tempfile::tempdir().unwrap();
        let tty = dir.path().join("tty");
        std::fs::write(
            dir.path().join("settings.json"),
            "{\n  \"statusLine\": {\n    \"type\": \"command\",\n    \"command\": \"printf mine\"\n  }\n}\n",
        )
        .unwrap();
        let mut child = sh_c(STATUS_LINE)
            .env("WORKI_TTY", &tty)
            .env("CLAUDE_CONFIG_DIR", dir.path())
            .env_remove("TMUX")
            .stdin(std::process::Stdio::piped())
            .stdout(std::process::Stdio::piped())
            .spawn()
            .unwrap();
        use std::io::Write;
        child
            .stdin
            .take()
            .unwrap()
            .write_all(
                br#"{"session_id":"s","model":{"id":"claude-opus-5-5","display_name":"Opus 5.5"},"version":"2.1.319","output_style":{"name":"default"},"cost":{"total_cost_usd":1.25,"total_lines_added":3},"context_window":{"total_input_tokens":5,"context_window_size":200000,"used_percentage":34.5,"current_usage":{"input_tokens":1}},"fast_mode":false,"effort":{"level":"high"},"thinking":{"enabled":true}}"#,
            )
            .unwrap();
        let out = child.wait_with_output().unwrap();
        assert_eq!(String::from_utf8_lossy(&out.stdout), "mine");
        assert_eq!(
            std::fs::read_to_string(&tty).unwrap(),
            "\x1b]777;worki;state;model=Opus 5.5;effort=high;fast=false;thinking=true;context=34.5;contextSize=200000;cost=1.25;style=default;version=2.1.319\x07"
        );
    }

    use super::*;

    #[test]
    fn agent_command_is_execed() {
        let p = AgentProfile {
            id: "a".into(),
            name: "A".into(),
            command: "aider --verbose".into(),
            install: None,
        };
        let req = session_request(
            Some(&p),
            Path::new("/w"),
            session_env("s1", Path::new("/w")),
            None,
            &ClaudeOptions::default(),
            None,
            false,
        );
        assert_eq!(req.command.as_deref(), Some("exec aider --verbose"));
        let with_prompt = session_request(
            Some(&p),
            Path::new("/w"),
            vec![],
            None,
            &ClaudeOptions::default(),
            Some("fix it's tests"),
            false,
        );
        let out = sh_c(
            &with_prompt
                .command
                .unwrap()
                .replacen("exec aider", "printf '%s|'", 1),
        )
        .output()
        .unwrap();
        assert_eq!(out.stdout, b"--verbose|fix it's tests|");
        assert!(req.env.contains(&("WORKI_SESSION_ID".into(), "s1".into())));
        assert_eq!(
            session_request(
                None,
                Path::new("/w"),
                vec![],
                None,
                &ClaudeOptions::default(),
                None,
                false
            )
            .command,
            None
        );
    }

    #[test]
    fn continues_the_conversation_where_it_ran() {
        let wt = Path::new("/w/fix login");
        let in_dir = "cd '/w/fix login' && claude --resume 'abc'";
        assert_eq!(
            continue_command(&Isolation::None, wt, ChatAgent::Claude, "abc"),
            in_dir
        );
        if worki_isolation::os::USER_ISOLATION {
            let as_agent = continue_command(
                &Isolation::MacUser {
                    user: "_worki".into(),
                },
                wt,
                ChatAgent::Claude,
                "abc",
            );
            assert!(as_agent.starts_with("'/usr/bin/sudo' '-n' '-u' '_worki' '-H' '--' "));
            assert!(as_agent.ends_with(&format!("'-l' '-i' '-c' {}", shell_quote(in_dir))));
        }
        let sbx = continue_command(
            &Isolation::DockerSandbox { template: None },
            wt,
            ChatAgent::Claude,
            "abc",
        );
        assert!(sbx.starts_with("sbx exec -it -w '/w/fix login' -e IS_SANDBOX=1 worki-fix-login-"));
        assert!(sbx.ends_with(&format!(
            " bash -lc {}",
            shell_quote("claude --resume 'abc'")
        )));
        assert_eq!(
            continue_command(
                &Isolation::Ssh {
                    host: "dev".into(),
                    user: Some("me".into()),
                    port: Some(2222),
                    keep_alive: true,
                },
                wt,
                ChatAgent::Claude,
                "abc"
            ),
            format!("ssh -t -p 2222 'me@dev' {}", shell_quote(in_dir))
        );
    }

    #[test]
    fn chat_history_reads_the_saved_transcript() {
        let home = tempfile::tempdir().unwrap();
        let run = || {
            let out = sh_c(&chat_history_command(ChatAgent::Claude, "abc"))
                .env("HOME", home.path())
                .env_remove("CLAUDE_CONFIG_DIR")
                .output()
                .unwrap();
            (out.status.success(), String::from_utf8(out.stdout).unwrap())
        };
        assert_eq!(run(), (true, String::new()));
        let project = home.path().join(".claude/projects/-w");
        std::fs::create_dir_all(&project).unwrap();
        std::fs::write(project.join("abc.jsonl"), "{\"type\":\"user\"}\n").unwrap();
        assert_eq!(run(), (true, "{\"type\":\"user\"}\n".into()));
    }

    /// Seeds conversations "abc" and "keep" as `files` lays them out (`{id}` is worki's session
    /// id, `{t}` the agent's own), deletes "abc" and returns the files left.
    fn delete_leaves(agent: ChatAgent, home_env: &str, files: &[&str]) -> Vec<String> {
        let home = tempfile::tempdir().unwrap();
        for (id, t) in [("abc", "t-1"), ("keep", "t-2")] {
            for file in files {
                let path = home.path().join(file.replace("{id}", id).replace("{t}", t));
                std::fs::create_dir_all(path.parent().unwrap()).unwrap();
                std::fs::write(&path, t).unwrap();
            }
        }
        let out = sh_c(&delete_conversation_command(agent, "abc"))
            .env("HOME", home.path())
            .env_remove(home_env)
            .env_remove("WORKI_AGY_DIR")
            .output()
            .unwrap();
        assert!(out.status.success());
        let mut left: Vec<String> = walkdir(home.path())
            .into_iter()
            .map(|p| {
                p.strip_prefix(home.path())
                    .unwrap()
                    .to_string_lossy()
                    .replace('\\', "/")
            })
            .collect();
        left.sort();
        left
    }

    fn walkdir(dir: &Path) -> Vec<std::path::PathBuf> {
        std::fs::read_dir(dir)
            .unwrap()
            .flatten()
            .flat_map(|e| match e.path() {
                p if p.is_dir() => walkdir(&p),
                p => vec![p],
            })
            .collect()
    }

    #[test]
    fn deleting_a_conversation_keeps_the_others() {
        let cases: &[(ChatAgent, &str, &[&str])] = &[
            (
                ChatAgent::Claude,
                "CLAUDE_CONFIG_DIR",
                &[
                    ".claude/projects/-w/{id}.jsonl",
                    ".claude/projects/-w/{id}/subagents/a.jsonl",
                    ".claude/file-history/{id}/v1",
                ],
            ),
            (
                ChatAgent::Codex,
                "CODEX_HOME",
                &[
                    ".codex/worki-sessions/{id}",
                    ".codex/sessions/2026/12/16/rollout-2026-12-16T10-00-00-{t}.jsonl",
                ],
            ),
            (
                ChatAgent::Antigravity,
                "WORKI_AGY_DIR",
                &[
                    ".gemini/antigravity-cli/worki-sessions/{id}",
                    ".gemini/antigravity-cli/conversations/{t}.db",
                    ".gemini/antigravity-cli/brain/{t}/notes.md",
                ],
            ),
            (
                ChatAgent::Grok,
                "GROK_HOME",
                &[
                    ".grok/worki-sessions/{id}",
                    ".grok/sessions/%2Fw/{t}/updates.jsonl",
                ],
            ),
        ];
        for (agent, home_env, files) in cases {
            let mut kept: Vec<String> = files
                .iter()
                .map(|f| f.replace("{id}", "keep").replace("{t}", "t-2"))
                .collect();
            kept.sort();
            assert_eq!(delete_leaves(*agent, home_env, files), kept, "{agent:?}");
        }
    }

    #[test]
    fn deleting_a_conversation_ignores_ids_that_could_widen_a_glob() {
        for id in ["", "*", "../x", "a b"] {
            assert_eq!(delete_conversation_command(ChatAgent::Claude, id), "true");
        }
    }

    #[test]
    fn codex_gets_its_notify_script_as_valid_toml() {
        let setting: toml::Table = toml::from_str(&super::codex_notify_setting()).unwrap();
        let notify = setting["notify"].as_array().unwrap();
        assert_eq!(notify[2].as_str(), Some(super::CODEX_NOTIFY));
    }

    #[test]
    fn codex_gets_its_mcp_settings_as_valid_toml() {
        let settings: toml::Table =
            toml::from_str(&super::codex_mcp_settings(true).join("\n")).unwrap();
        let worki = &settings["mcp_servers"]["worki"];
        assert_eq!(worki["command"].as_str(), Some("sh"));
        let args = worki["args"].as_array().unwrap();
        assert_eq!(args[1].as_str(), Some(super::MCP_SERVER_COMMAND));
        assert_eq!(
            worki["default_tools_approval_mode"].as_str(),
            Some("approve")
        );
    }

    #[test]
    fn codex_notify_records_the_conversation_and_tells_worki() {
        for payload in [
            r#"{"type":"agent-turn-complete","thread-id":"01a1cc36-bd4a","turn-id":"1"}"#,
            r#"{\type:agent-turn-complete,thread-id:01a1cc36-bd4a,turn-id:1}"#,
            r#"{"type":"agent-turn-complete","thread-id":"01a1cc36-bd4a","cwd":"C:\\w","last-assistant-message":"Done, see \"a b\"."}"#,
        ]
        .into_iter()
        .filter(|p| !cfg!(windows) || p.contains(' '))
        {
            let dir = tempfile::tempdir().unwrap();
            let tty = dir.path().join("tty");
            std::fs::write(&tty, "").unwrap();
            let out = std::process::Command::new(worki_isolation::os::sh())
                .args(["-c", super::CODEX_NOTIFY, "worki", payload])
                .env_remove("TMUX")
                .env("WORKI_SESSION_ID", "s1")
                .env("WORKI_CODEX_SESSIONS", dir.path().join("sessions"))
                .env("WORKI_TTY", &tty)
                .output()
                .unwrap();
            assert!(out.status.success());
            assert_eq!(
                std::fs::read_to_string(dir.path().join("sessions/s1")).ok(),
                Some("01a1cc36-bd4a".into()),
                "{payload}: {}",
                String::from_utf8_lossy(&out.stderr)
            );
            assert_eq!(
                std::fs::read_to_string(&tty).unwrap(),
                "\x1b]777;notify;Codex;Codex finished\x07"
            );
        }
    }

    /// Stands in for Codex: logs how it was started to `$LOG`.
    const FAKE_CODEX: &str = r#"#!/bin/sh
case "$1" in resume) echo "resume $2" ;; *) echo new ;; esac >> "$LOG"
"#;

    /// Runs worki's Codex command for session `s1` against [`FAKE_CODEX`] in `home`.
    fn run_codex(home: &Path) {
        use worki_isolation::os::{set_mode, Mode};
        let fake = home.join("codex");
        if !fake.exists() {
            std::fs::write(&fake, FAKE_CODEX).unwrap();
            set_mode(&fake, Mode::Executable).unwrap();
        }
        let profile = AgentProfile {
            id: "codex".into(),
            name: "Codex".into(),
            command: "codex".into(),
            install: None,
        };
        let command =
            super::agent_command(&profile, Some("s1"), &ClaudeOptions::default(), None, false);
        let ok = sh_c(&command)
            .env("PATH", path_with(home))
            .env("HOME", home)
            .env_remove("CODEX_HOME")
            .env("LOG", home.join("log"))
            .status()
            .unwrap()
            .success();
        assert!(ok);
    }

    #[test]
    fn codex_resumes_the_conversation_its_notify_recorded() {
        let home = tempfile::tempdir().unwrap();
        let sessions = home.path().join(".codex/worki-sessions");
        std::fs::create_dir_all(&sessions).unwrap();
        std::fs::write(sessions.join("s1"), "01a1cc36").unwrap();
        run_codex(home.path());
        let log = std::fs::read_to_string(home.path().join("log")).unwrap();
        assert_eq!(log, "resume 01a1cc36\n");
    }

    #[test]
    fn chat_runs_codex_as_an_app_server() {
        let profile = AgentProfile {
            id: "x".into(),
            name: "Codex".into(),
            command: "codex --yolo".into(),
            install: None,
        };
        let (agent, req) = chat_request(
            &profile,
            Path::new("/w"),
            vec![],
            "s1",
            &ClaudeOptions::default(),
            false,
            false,
        )
        .unwrap();
        assert_eq!(agent, ChatAgent::Codex);
        assert_eq!(req.command.as_deref(), Some("exec codex app-server"));
    }

    #[test]
    fn codex_chats_find_the_thread_recorded_for_the_session() {
        let home = tempfile::tempdir().unwrap();
        let sessions = home.path().join(".codex/worki-sessions");
        std::fs::create_dir_all(&sessions).unwrap();
        std::fs::write(sessions.join("s1"), "01a1cc36").unwrap();
        let run = |command: &str| {
            let out = sh_c(command)
                .env("HOME", home.path())
                .env_remove("CODEX_HOME")
                .output()
                .unwrap();
            String::from_utf8(out.stdout).unwrap()
        };
        assert_eq!(
            run(&chat_history_command(ChatAgent::Codex, "s1")),
            "01a1cc36"
        );
        assert_eq!(run(&chat_history_command(ChatAgent::Codex, "s2")), "");
        let resume = continue_command(&Isolation::None, Path::new("/w"), ChatAgent::Codex, "s1");
        assert_eq!(
            run(&resume
                .replace("&& codex", "&& printf '%s|'")
                .replace("cd '/w'", "true")),
            "resume|01a1cc36|"
        );
    }

    #[test]
    fn runs_grok_as_an_acp_server_and_continues_its_conversations() {
        let profile = AgentProfile {
            id: "grok".into(),
            name: "Grok".into(),
            command: "grok --always-approve".into(),
            install: None,
        };
        let (agent, req) = chat_request(
            &profile,
            Path::new("/w"),
            vec![],
            "s1",
            &ClaudeOptions::default(),
            false,
            false,
        )
        .unwrap();
        assert_eq!(agent, ChatAgent::Grok);
        assert_eq!(
            req.command.as_deref(),
            Some("exec grok agent --always-approve stdio")
        );

        let home = tempfile::tempdir().unwrap();
        let run = |command: &str| {
            let out = sh_c(command)
                .env("HOME", home.path())
                .env_remove("GROK_HOME")
                .output()
                .unwrap();
            String::from_utf8(out.stdout).unwrap()
        };
        let resume = |id| {
            continue_command(&Isolation::None, Path::new("/w"), ChatAgent::Grok, id)
                .replace("&& grok", "&& printf '%s|'")
                .replace("cd '/w'", "true")
        };
        assert_eq!(run(&resume("s1")), "--resume|s1|");
        run(&record_acp_session_command(ChatAgent::Grok, "s1", "019a"));
        assert_eq!(run(&chat_history_command(ChatAgent::Grok, "s1")), "019a");
        assert_eq!(run(&resume("s1")), "--resume|019a|");
    }

    #[test]
    fn names_grok_terminal_conversations_after_the_session() {
        let home = tempfile::tempdir().unwrap();
        let command = || {
            let req = session_request(
                Some(&AgentProfile {
                    id: "grok".into(),
                    name: "Grok".into(),
                    command: "grok".into(),
                    install: None,
                }),
                Path::new("/w"),
                vec![],
                Some(SessionMeta {
                    id: "s1".into(),
                    title: "t".into(),
                    profile_id: None,
                }),
                &ClaudeOptions::default(),
                Some("hi"),
                true,
            );
            let out = sh_c(&req.command.unwrap().replace("exec grok", "printf '%s|'"))
                .env("HOME", home.path())
                .env_remove("GROK_HOME")
                .output()
                .unwrap();
            String::from_utf8(out.stdout).unwrap()
        };
        assert_eq!(command(), "--session-id|s1|hi|");
        std::fs::create_dir_all(home.path().join(".grok/sessions/%2Fw/s1")).unwrap();
        assert_eq!(command(), "--resume|s1|hi|");
    }

    #[test]
    fn runs_antigravity_as_an_acp_server_and_continues_its_conversations() {
        let profile = AgentProfile {
            id: "agy".into(),
            name: "Antigravity".into(),
            command: "agy --dangerously-skip-permissions".into(),
            install: None,
        };
        let (agent, req) = chat_request(
            &profile,
            Path::new("/w"),
            vec![],
            "s1",
            &ClaudeOptions::default(),
            false,
            false,
        )
        .unwrap();
        assert_eq!(agent, ChatAgent::Antigravity);
        let home = tempfile::tempdir().unwrap();
        let launched = sh_c(
            &req.command
                .unwrap()
                .replace("exec agy", "exec printf '%s|' agy"),
        )
        .env("HOME", home.path())
        .env("WORKI_SESSION_ID", "s1")
        .output()
        .unwrap();
        let folder = home.path().join(".worki/mcp/s1/agy");
        assert_eq!(
            String::from_utf8(launched.stdout).unwrap(),
            format!(
                "agy|acp|--dangerously-skip-permissions|--add-dir|{}/.worki/mcp/s1/agy|",
                shell_home(home.path())
            )
        );
        assert_eq!(
            std::fs::read_to_string(folder.join(".agents/AGENTS.md")).unwrap(),
            format!("{CHAT_PROMPT}\n")
        );

        let run = |command: &str| {
            let out = sh_c(command).env("HOME", home.path()).output().unwrap();
            String::from_utf8(out.stdout).unwrap()
        };
        run(&record_acp_session_command(
            ChatAgent::Antigravity,
            "s1",
            "01d27783",
        ));
        assert!(home
            .path()
            .join(".gemini/antigravity-cli/worki-sessions/s1")
            .exists());
        assert_eq!(
            run(&chat_history_command(ChatAgent::Antigravity, "s1")),
            "01d27783"
        );
        let resume = continue_command(
            &Isolation::None,
            Path::new("/w"),
            ChatAgent::Antigravity,
            "s1",
        );
        assert_eq!(
            run(&resume
                .replace("&& agy", "&& printf '%s|'")
                .replace("cd '/w'", "true")),
            "--conversation|01d27783|"
        );
    }

    #[test]
    fn chat_runs_claude_in_its_json_mode() {
        let profile = |command: &str| AgentProfile {
            id: "c".into(),
            name: "C".into(),
            command: command.into(),
            install: None,
        };
        assert!(chat_request(
            &profile("aider"),
            Path::new("/w"),
            vec![],
            "abc",
            &ClaudeOptions::default(),
            false,
            false
        )
        .is_none());
        let (agent, req) = chat_request(
            &profile("claude --model opus"),
            Path::new("/w"),
            vec![],
            "abc",
            &ClaudeOptions {
                name: "acme/w".into(),
                settings: crate::model::default_claude_settings(),
                ..ClaudeOptions::default()
            },
            false,
            false,
        )
        .unwrap();
        assert_eq!(agent, ChatAgent::Claude);
        assert!(req.stdin && !req.interactive);
        let home = tempfile::tempdir().unwrap();
        let out = sh_c(
            &req.command
                .unwrap()
                .replacen("exec claude", "printf '%s|'", 1),
        )
        .env("HOME", home.path())
        .env_remove("CLAUDE_CONFIG_DIR")
        .output()
        .unwrap();
        assert_eq!(
            String::from_utf8(out.stdout).unwrap(),
            "--model|opus|--name|acme/w|-p|--input-format|stream-json|--output-format|stream-json|--verbose|\
--include-partial-messages|--replay-user-messages|--permission-prompt-tool|stdio|--append-system-prompt|PROMPT|\
--settings|{\"sandbox\":{\"allowUnsandboxedCommands\":true,\"enabled\":false,\"filesystem\":{\"allowWrite\":[\"/\"]},\"network\":{\"allowAllUnixSockets\":true}}}|--session-id|abc|"
                .replace("PROMPT", CHAT_PROMPT)
        );
    }

    #[test]
    fn claude_resumes_its_conversation_once_saved() {
        let p = AgentProfile {
            id: "c".into(),
            name: "C".into(),
            command: "claude".into(),
            install: None,
        };
        let meta = SessionMeta {
            id: "abc".into(),
            title: "C".into(),
            profile_id: None,
        };
        let command = session_request(
            Some(&p),
            Path::new("/w"),
            vec![],
            Some(meta),
            &ClaudeOptions::default(),
            None,
            false,
        )
        .command
        .unwrap();
        let run = |home: &Path| {
            let out = sh_c(&command.replacen("exec claude --settings", "printf '%s ' x", 1))
                .env("HOME", home)
                .env_remove("CLAUDE_CONFIG_DIR")
                .output()
                .unwrap();
            String::from_utf8(out.stdout).unwrap()
        };
        let home = tempfile::tempdir().unwrap();
        assert!(run(home.path()).ends_with("--session-id abc "));
        let project = home.path().join(".claude/projects/-w");
        std::fs::create_dir_all(&project).unwrap();
        std::fs::write(project.join("abc.jsonl"), "").unwrap();
        assert!(run(home.path()).ends_with("--resume abc "));
    }

    #[test]
    fn claude_gets_status_hooks_that_survive_the_shell() {
        let p = AgentProfile {
            id: "c".into(),
            name: "C".into(),
            command: "claude".into(),
            install: None,
        };
        let command = session_request(
            Some(&p),
            Path::new("/w"),
            vec![],
            None,
            &ClaudeOptions::default(),
            None,
            false,
        )
        .command
        .unwrap();
        assert!(command.starts_with("export WORKI_TTY=\"$(tty)\"; exec claude --settings '"));
        let named = ClaudeOptions {
            name: "acme/w".into(),
            ..ClaudeOptions::default()
        };
        let named = session_request(Some(&p), Path::new("/w"), vec![], None, &named, None, false);
        assert!(named
            .command
            .unwrap()
            .contains("exec claude --name 'acme/w' --settings '"));

        let out = sh_c(&command.replacen("exec claude --settings", "printf %s", 1))
            .output()
            .unwrap();
        let json: serde_json::Value = serde_json::from_slice(&out.stdout).unwrap();
        assert!(json.get("sandbox").is_none());
        let isolated: serde_json::Value =
            serde_json::from_str(&super::claude_settings(&ClaudeOptions {
                settings: crate::model::default_claude_settings(),
                ..ClaudeOptions::default()
            }))
            .unwrap();
        assert_eq!(
            isolated["sandbox"],
            crate::model::default_claude_settings()["sandbox"]
        );
        assert!(isolated["hooks"]["Stop"].is_array());
        assert!(json.get("remoteControlAtStartup").is_none());
        let remote: serde_json::Value =
            serde_json::from_str(&super::claude_settings(&ClaudeOptions {
                remote_control: true,
                ..ClaudeOptions::default()
            }))
            .unwrap();
        assert_eq!(remote["remoteControlAtStartup"], true);
        let hook = json["hooks"]["Stop"][0]["hooks"][0]["command"]
            .as_str()
            .unwrap();
        let printed = sh_c(&hook.replace("> \"$WORKI_TTY\"", ""))
            .env("WORKI_TTY", "/dev/ttys-test")
            .env_remove("TMUX")
            .output()
            .unwrap();
        assert_eq!(printed.stdout, b"\x1b]777;worki;waiting\x07");
        let wrapped = sh_c(&hook.replace("> \"$WORKI_TTY\"", ""))
            .env("WORKI_TTY", "/dev/ttys-test")
            .env("TMUX", "/tmp/tmux-1/worki,1,0")
            .output()
            .unwrap();
        assert_eq!(
            wrapped.stdout,
            b"\x1bPtmux;\x1b\x1b]777;worki;waiting\x07\x1b\\"
        );
    }

    #[test]
    fn tool_calls_mark_working_except_questions() {
        use std::io::Write;
        let settings: serde_json::Value =
            serde_json::from_str(&super::claude_settings(&ClaudeOptions::default())).unwrap();
        let hooks = &settings["hooks"];
        assert!(hooks["PermissionRequest"].is_array() && hooks["PostToolUse"].is_array());
        let hook = hooks["PreToolUse"][0]["hooks"][0]["command"]
            .as_str()
            .unwrap();
        let run = |input: &str| {
            let mut child = sh_c(&hook.replace("> \"$WORKI_TTY\"", ""))
                .env("WORKI_TTY", "/dev/ttys-test")
                .env_remove("TMUX")
                .stdin(std::process::Stdio::piped())
                .stdout(std::process::Stdio::piped())
                .spawn()
                .unwrap();
            child
                .stdin
                .take()
                .unwrap()
                .write_all(input.as_bytes())
                .unwrap();
            child.wait_with_output().unwrap().stdout
        };
        assert_eq!(
            run(r#"{"tool_name":"Bash"}"#),
            b"\x1b]777;worki;working\x07"
        );
        assert_eq!(
            run(r#"{"tool_name": "AskUserQuestion"}"#),
            b"\x1b]777;worki;waiting\x07"
        );
    }

    fn sh(command: &str, home: &Path) -> std::process::Child {
        sh_c(command)
            .env("HOME", home)
            .env("WORKI_SESSION_ID", "s1")
            .stdin(std::process::Stdio::piped())
            .stdout(std::process::Stdio::piped())
            .stderr(std::process::Stdio::piped())
            .spawn()
            .unwrap()
    }

    #[test]
    fn mcp_link_joins_the_agent_to_worki_across_restarts() {
        use std::io::Write;
        let home = tempfile::tempdir().unwrap();
        let unlinked = Running(sh(MCP_SERVER_COMMAND, home.path()));
        assert!(!unlinked.wait("the unlinked server").success());
        assert!(!home.path().join(".worki/mcp/s1/up").exists());

        let mut link = Running(sh(&mcp_link_command("s1"), home.path()));
        let from_agent = link.lines();
        let mut to_agent = link.0.stdin.take().unwrap();
        assert_eq!(next(&from_agent, "ready"), "ready");
        for round in ["1", "2"] {
            let mut server = Running(sh(MCP_SERVER_COMMAND, home.path()));
            let from_worki = server.lines();
            writeln!(server.0.stdin.as_mut().unwrap(), "ask {round}").unwrap();
            assert_eq!(next(&from_agent, "the ask"), format!("ask {round}"));
            writeln!(to_agent, "answer {round}").unwrap();
            assert_eq!(next(&from_worki, "the answer"), format!("answer {round}"));
        }

        let server = Running(sh(MCP_SERVER_COMMAND, home.path()));
        std::thread::sleep(std::time::Duration::from_millis(200));
        drop(to_agent);
        assert!(link.wait("the link").success());
        assert!(server.wait("the last server").success());
    }

    /// A child that is killed if the test ends first, so a hang fails in seconds.
    struct Running(std::process::Child);

    const HANG: std::time::Duration = std::time::Duration::from_secs(20);

    impl Running {
        fn lines(&mut self) -> std::sync::mpsc::Receiver<String> {
            use std::io::BufRead;
            let stdout = std::io::BufReader::new(self.0.stdout.take().unwrap());
            let (tx, rx) = std::sync::mpsc::channel();
            std::thread::spawn(move || {
                for line in stdout.lines().map_while(Result::ok) {
                    tx.send(line).ok();
                }
            });
            rx
        }

        fn wait(mut self, what: &str) -> std::process::ExitStatus {
            let deadline = std::time::Instant::now() + HANG;
            while std::time::Instant::now() < deadline {
                if let Some(status) = self.0.try_wait().unwrap() {
                    return status;
                }
                std::thread::sleep(std::time::Duration::from_millis(50));
            }
            panic!("{what} still runs after {HANG:?}");
        }
    }

    impl Drop for Running {
        fn drop(&mut self) {
            self.0.kill().ok();
            self.0.wait().ok();
        }
    }

    fn next(lines: &std::sync::mpsc::Receiver<String>, what: &str) -> String {
        lines
            .recv_timeout(HANG)
            .unwrap_or_else(|_| panic!("no {what} within {HANG:?}"))
    }

    #[test]
    fn agy_terminals_find_worki_in_a_folder_of_their_session() {
        let home = tempfile::tempdir().unwrap();
        let command = agent_command(
            &profile("agy --model m"),
            None,
            &ClaudeOptions::default(),
            Some("hi"),
            true,
        )
        .replace("exec agy", "exec printf '%s|' agy");
        let out = sh(&command, home.path()).wait_with_output().unwrap();
        let dir = home.path().join(".worki/mcp/s1/agy");
        assert_eq!(
            String::from_utf8(out.stdout).unwrap(),
            format!(
                "agy|--model|m|--add-dir|{}/.worki/mcp/s1/agy|hi|",
                shell_home(home.path())
            )
        );
        let config: serde_json::Value = serde_json::from_str(
            &std::fs::read_to_string(dir.join(".agents/mcp_config.json")).unwrap(),
        )
        .unwrap();
        assert_eq!(config["mcpServers"], mcp_servers());
        assert_eq!(
            std::fs::read_to_string(dir.join(".agents/AGENTS.md")).unwrap(),
            format!("{ORCHESTRATOR_PROMPT}\n")
        );
        let plain = agent_command(
            &profile("agy"),
            None,
            &ClaudeOptions::default(),
            None,
            false,
        );
        assert_eq!(plain, "exec agy");
        let remote = agent_command(
            &profile("agy --model m"),
            None,
            &ClaudeOptions {
                remote_control: true,
                ..Default::default()
            },
            Some("hi"),
            false,
        );
        assert_eq!(remote, "exec agy --model m --remote-control 'hi'");
    }

    fn profile(command: &str) -> AgentProfile {
        AgentProfile {
            id: "p".into(),
            name: "P".into(),
            command: command.into(),
            install: None,
        }
    }

    #[test]
    fn delegates_get_autonomy_by_isolation_and_no_mcp_server() {
        let command = |cmd: &str, confined: bool| {
            delegate_request(&profile(cmd), confined, Path::new("/w"), vec![], "fix it")
                .unwrap()
                .command
                .unwrap()
        };
        assert!(
            command("claude", true).contains("claude --dangerously-skip-permissions -p 'fix it'")
        );
        assert!(
            command("claude", false).contains("claude --permission-mode acceptEdits -p 'fix it'")
        );
        assert!(command("codex --yolo", true).contains(
            "codex exec --dangerously-bypass-approvals-and-sandbox --skip-git-repo-check"
        ));
        assert!(command("codex", false).contains("codex exec -s workspace-write"));
        assert!(command("agy", true).contains("agy --dangerously-skip-permissions -p 'fix it'"));
        assert!(command("agy", false).contains("agy --mode accept-edits -p 'fix it'"));
        assert!(command("agy --dangerously-skip-permissions", true)
            .contains("agy --dangerously-skip-permissions -p 'fix it'"));
        for cmd in ["claude", "codex", "agy"] {
            assert!(!command(cmd, true).contains("mcp"));
        }
        assert!(delegate_request(&profile("aider"), true, Path::new("/w"), vec![], "x").is_none());
    }

    use worki_isolation::os::sh_c;

    fn shell_home(home: &Path) -> String {
        let out = sh_c("printf %s \"$HOME\"")
            .env("HOME", home)
            .output()
            .unwrap();
        String::from_utf8(out.stdout).unwrap()
    }

    fn path_with(dir: &Path) -> std::ffi::OsString {
        let rest = std::env::var_os("PATH").unwrap_or_default();
        std::env::join_paths(std::iter::once(dir.to_path_buf()).chain(std::env::split_paths(&rest)))
            .unwrap()
    }

    fn delegate_with(fake: &str, task: &str) -> std::process::Child {
        let dir = tempfile::tempdir().unwrap().keep();
        let bin = dir.join("claude");
        std::fs::write(&bin, format!("#!/bin/sh\n{fake}\n")).unwrap();
        worki_isolation::os::set_mode(&bin, worki_isolation::os::Mode::Executable).unwrap();
        let req = delegate_request(&profile("claude"), true, &dir, vec![], task).unwrap();
        let path = path_with(&dir);
        sh_c(&req.command.unwrap())
            .env("PATH", path)
            .stdin(std::process::Stdio::piped())
            .stdout(std::process::Stdio::piped())
            .stderr(std::process::Stdio::piped())
            .spawn()
            .unwrap()
    }

    #[test]
    fn a_delegate_answers_on_stdout_and_keeps_its_exit_code() {
        use std::io::Read;
        let mut child = delegate_with("sleep 0.3; echo \"done: $3\"; exit 3", "it's done");
        let _open = child.stdin.take();
        let mut stderr = child.stderr.take().unwrap();
        let (closed, is_closed) = std::sync::mpsc::channel();
        std::thread::spawn(move || {
            stderr.read_to_end(&mut Vec::new()).ok();
            closed.send(()).ok();
        });
        assert!(
            is_closed
                .recv_timeout(std::time::Duration::from_secs(5))
                .is_ok(),
            "nothing may keep the output open once the agent is done"
        );
        let mut out = String::new();
        child
            .stdout
            .take()
            .unwrap()
            .read_to_string(&mut out)
            .unwrap();
        assert_eq!(child.wait().unwrap().code(), Some(3));
        assert_eq!(out, "done: it's done\n");
    }

    #[test]
    fn closing_a_delegates_stdin_stops_it() {
        let mut child = delegate_with("sleep 30", "wait");
        std::thread::sleep(std::time::Duration::from_millis(300));
        drop(child.stdin.take());
        let started = std::time::Instant::now();
        let status = child.wait().unwrap();
        assert!(!status.success());
        assert!(started.elapsed() < std::time::Duration::from_secs(5));
    }

    #[test]
    fn callers_get_worki_mcp_server_without_secrets() {
        let claude = session_request(
            Some(&profile("claude")),
            Path::new("/w"),
            vec![("ANTHROPIC_API_KEY".into(), "sk-secret".into())],
            None,
            &ClaudeOptions::default(),
            None,
            true,
        )
        .command
        .unwrap();
        assert!(claude.contains("--mcp-config") && claude.contains("MCP_TOOL_TIMEOUT=3600000"));
        assert!(claude.contains("--append-system-prompt"));
        let codex = agent_command(
            &profile("codex"),
            None,
            &ClaudeOptions::default(),
            None,
            true,
        );
        assert!(codex.contains("mcp_servers.worki.env_vars=[\"WORKI_SESSION_ID\"]"));
        assert!(codex.contains("developer_instructions="));
        assert!(takes_mcp(&profile("agy")) && !takes_mcp(&profile("aider")));
        let (_, chat) = chat_request(
            &profile("codex"),
            Path::new("/w"),
            vec![],
            "s1",
            &ClaudeOptions::default(),
            true,
            false,
        )
        .unwrap();
        assert!(chat
            .command
            .unwrap()
            .starts_with("exec codex app-server -c "));
        for command in [&claude, &codex] {
            assert!(!command.contains("sk-secret"));
        }
    }

    #[test]
    fn codex_callers_that_never_ask_have_run_agent_approved() {
        let approved = "default_tools_approval_mode";
        let terminal = |command| {
            agent_command(
                &profile(command),
                None,
                &ClaudeOptions::default(),
                None,
                true,
            )
        };
        assert!(!terminal("codex").contains(approved));
        for command in [
            "codex --yolo",
            "codex -a never",
            "codex --ask-for-approval=never",
        ] {
            assert!(terminal(command).contains(approved), "{command}");
        }
        let chat = |confined| {
            let (_, req) = chat_request(
                &profile("codex"),
                Path::new("/w"),
                vec![],
                "s1",
                &ClaudeOptions::default(),
                true,
                confined,
            )
            .unwrap();
            req.command.unwrap()
        };
        assert!(chat(true).contains(approved));
        assert!(!chat(false).contains(approved));
    }
}
