use super::*;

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
light palette (it is shown on white).
To show an image file, such as a screenshot, write ![what it shows](/absolute/path.png). PNG, JPEG, \
GIF and WebP files up to 5 MB work; write a space in the path as %20.";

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

pub(super) fn agent_command(
    profile: &AgentProfile,
    session_id: Option<&str>,
    claude: &ClaudeOptions,
    prompt: Option<&str>,
    mcp: bool,
) -> String {
    let prompt_text = prompt.filter(|p| !p.trim().is_empty());
    let prompt = prompt_text
        .map(|p| format!(" {}", shell_quote(p)))
        .unwrap_or_default();
    match profile.executable() {
        Some("claude") => claude_command(profile, session_id, claude, &prompt, mcp),
        Some("codex") => codex_command(profile, session_id, &prompt, mcp),
        Some("agy") => agy_command(profile, claude.remote_control, &prompt, mcp),
        Some("grok") => grok_command(profile, session_id, &prompt),
        Some("opencode") => opencode_command(profile, prompt_text, mcp),
        _ => format!("exec {}{prompt}", profile.command),
    }
}

/// OpenCode takes instructions only from files its config names, so worki writes them into a
/// folder of the session's own and passes the config in `OPENCODE_CONFIG_CONTENT`, which OpenCode
/// merges into the user's own. With `mcp_server` the config also names worki's MCP server.
pub(super) fn opencode_config(instructions: &str, mcp_server: bool) -> String {
    const DIR: &str = "@WORKI_DIR@";
    let mut config = serde_json::json!({
        "instructions": [format!("{DIR}/AGENTS.md")],
        "experimental": { "mcp_timeout": MCP_TOOL_TIMEOUT_SECS * 1000 },
    });
    if mcp_server {
        config["mcp"] = serde_json::json!({ "worki": {
            "type": "local",
            "command": ["sh", "-c", MCP_SERVER_COMMAND],
            "timeout": MCP_TOOL_TIMEOUT_SECS * 1000,
        }});
    }
    let config = config.to_string();
    let (before, after) = config.split_once(DIR).expect("the instructions path");
    format!(
        "d={MCP_DIR}/opencode; mkdir -p \"$d\" && printf '%s\\n' {} > \"$d/AGENTS.md\" && \
export OPENCODE_CONFIG_CONTENT={}{}{}; ",
        shell_quote(instructions),
        shell_quote(before),
        native_path_word("d"),
        shell_quote(after)
    )
}

/// OpenCode's terminal takes its first message with `--prompt`: a word after its flags names the
/// project folder. `--standalone` keeps it off OpenCode's shared background server, which would
/// ignore this session's env and config.
pub(super) fn opencode_command(profile: &AgentProfile, prompt: Option<&str>, mcp: bool) -> String {
    let prompt = prompt
        .map(|p| format!(" --prompt {}", shell_quote(p)))
        .unwrap_or_default();
    let config = if mcp {
        opencode_config(ORCHESTRATOR_PROMPT, true)
    } else {
        String::new()
    };
    format!("{config}exec {} --standalone{prompt}", profile.command)
}

/// agy takes instructions, and in its terminal MCP servers, only from files, so worki writes them
/// into a folder of the session's own rather than into the user's `~/.gemini`. Sets the
/// positional arguments to the flags that add it to agy's workspace.
pub(super) fn agy_folder(files: &[(&str, &str)]) -> String {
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
pub(super) fn grok_command(
    profile: &AgentProfile,
    session_id: Option<&str>,
    prompt: &str,
) -> String {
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

pub(super) fn agy_command(
    profile: &AgentProfile,
    remote_control: bool,
    prompt: &str,
    mcp: bool,
) -> String {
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

/// Agents whose conversation continues when a saved session starts again.
pub fn resumes(profile: &AgentProfile) -> bool {
    matches!(
        ChatAgent::of(profile),
        Some(ChatAgent::Claude | ChatAgent::Codex | ChatAgent::Grok)
    )
}

/// Claude runs hooks without a controlling terminal, so the shell records the session's terminal
/// device first and the hooks write there.
pub(super) fn claude_command(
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

pub(super) fn claude_name(name: &str) -> String {
    if name.is_empty() {
        String::new()
    } else {
        format!(" --name {}", shell_quote(name))
    }
}

pub(super) fn codex_command(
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

pub(super) fn codex_notify_setting() -> String {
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
pub(super) const CODEX_NOTIFY: &str = r#"p="$*"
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
pub(super) fn claude_conversation(id: &str) -> String {
    let id = shell_quote(id);
    format!(
        "if {}; then set -- --resume {id}; else set -- --session-id {id}; fi;",
        claude_saved(&id)
    )
}

/// Shell test for a saved Claude transcript; `id` is already shell-quoted.
pub(super) fn claude_saved(id: &str) -> String {
    format!("ls \"${{CLAUDE_CONFIG_DIR:-$HOME/.claude}}\"/projects/*/{id}.jsonl >/dev/null 2>&1")
}

pub(super) fn merge_json(base: &mut serde_json::Value, over: serde_json::Value) {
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
pub(super) fn claude_settings(claude: &ClaudeOptions) -> String {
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
pub(super) const STATUS_LINE: &str = r#"in=$(cat); st=$(printf '%s' "$in" | awk 'BEGIN { RS = "\001" }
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
pub(super) const USAGE_HOOK: &str = r#"t=$(sed -n 's/.*"transcript_path" *: *"\([^"]*\)".*/\1/p' | head -n 1); [ -n "$WORKI_TTY" ] && [ -f "$t" ] && u=$(awk '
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
