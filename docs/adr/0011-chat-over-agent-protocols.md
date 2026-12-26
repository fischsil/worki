# 0011 — Chat over the agents' own JSON protocols

Status: Accepted. The ACP/Antigravity part is **work in progress** (uncommitted `chat/acp.rs`).

## Context

A chat UI (Markdown, folded tool calls, permission buttons, visuals) is nicer than a terminal, but
scraping a TUI is fragile. Agents ship machine protocols; use those, and keep the terminal as the
alternative.

## Decision

- **Common model**: `ChatEvent` (`worki-pty/src/chat/mod.rs`), a tagged enum — Session, Options,
  Commands, User, UserRead, TextDelta/Text, ToolCall/ToolResult (with `parent` for subagents),
  Permission, PermissionResolved{elsewhere}, Notice, Status, BackgroundTasks, Suggestion,
  TurnEnded, Exited. Each line is stamped with `at`.
- **One `ChatProtocol` per agent**: a pure translator (lines in → events + stdin lines out). The
  chat host (`chat/host.rs`) owns all I/O over pipes (no PTY), keeps the last 20 stderr lines for
  `Exited.error`.
- **Same launcher**: `chat_request` builds `LaunchRequest{interactive:false, stdin:true}` and goes
  through `Backend::launch` ([0002](0002-pluggable-isolation-backends.md)).
- **Claude**: `claude -p --input-format stream-json --output-format stream-json --verbose
  --include-partial-messages --replay-user-messages --permission-prompt-tool stdio
  --append-system-prompt … [--settings …]`. Permissions via `control_request can_use_tool`;
  AskUserQuestion answers merged into `updatedInput`. Remote Control via a control message. Bypass
  mode isn't offered in the chat. History on resume is parsed from the transcript in
  `$CLAUDE_CONFIG_DIR/projects/*/<id>.jsonl`.
- **Codex**: `codex app-server` (JSON-RPC, profile flags dropped on purpose). Sandbox is
  `danger-full-access` when worki already confines the agent, else `workspace-write`. A message
  during a turn becomes `turn/steer`. Thread id stored at `$CODEX_HOME/worki-sessions/<id>`, shared
  with the terminal notify script. Remote Control uses Codex's experimental `remoteControl/*`
  methods (`initialize` opts in with `experimentalApi`): `enable`/`disable` with `ephemeral: true`,
  so the user's own Codex keeps its preference, and `pairing/start` for the code a device joins
  with (there is no session link). Chats start with it when
  `AgentSettings::codex_remote_control` is on, a setting of its own beside Claude's. While it is
  on, user messages worki didn't send are shown as coming from a paired device, and messages for
  other threads of the app-server are dropped. Enabling, pairing and disabling were tried against
  Codex 0.167; **continuing from a paired device was not.**
- **Antigravity (`agy`)**: ACP (`agy acp` + profile flags). Prompts are serialized (a second
  `session/prompt` would cancel the first). worki can't choose the session id, so it records it in
  `~/.gemini/antigravity-cli/worki-sessions/<id>`; `session/load` replays it.
  Its chat prompt is an `AGENTS.md` in a folder of the session's own, added with `--add-dir`
  ([0017](0017-agents-delegate-through-worki-mcp.md)).
- **Grok (`grok`)**: the same `AcpProtocol`, told which agent it is (`AcpAgent`) for its name and
  sign-in hint. Runs as `grok agent <profile flags> stdio`. Its chat prompt goes in `session/new`
  as `_meta.rules`. The session id is recorded in `$GROK_HOME/worki-sessions/<id>` like agy's.
  Grok signs itself in from `auth.json` or `XAI_API_KEY` at `initialize`, so worki sends no
  `authenticate`. **Not yet tried against a real `grok`.**
- **OpenCode (`opencode`)**: the same `AcpProtocol` (`AcpAgent::OpenCode`). Runs as
  `opencode acp` without the profile's flags, which are for its terminal UI. Its chat prompt is an
  `AGENTS.md` in a folder of the session's own, named under `instructions` in
  `OPENCODE_CONFIG_CONTENT`, which OpenCode merges into the user's config. The session id
  (`ses_…`) is recorded in `$XDG_DATA_HOME/opencode/worki-sessions/<id>`. OpenCode 2 sends only
  `configOptions`, not `models` and `modes`: worki reads the model and mode options (by
  `category`) from it and changes them with `session/set_config_option`; agents that send only
  `models` and `modes` still get `set_model` and `set_mode`. `initialize`, `session/new`,
  `session/load` (replay), `set_config_option` and full prompt turns with tool calls were tried
  against `opencode` 2.6.6. worki needs OpenCode 2 or later.
- **Attachments** are read by worki itself (text ≤ 512 KB, images ≤ 5 MB) so they reach agents in
  any isolation. **Any other file** (larger, or not text) would overflow the model's context, so
  worki writes it where the agent runs, to `$HOME/.worki/attachments/<session>/<random>/<name>`,
  with `Backend::write_home_file` (`attachment_files.rs`). The message
  names the path in the usual `<attached-file>` form. Limits: 100 MB for a file on worki's
  computer, 10 MB from a browser. The folder is outside the worktree, so nothing shows in git, and
  goes with the conversation (`delete_conversation_command`). Claude gets it as `--add-dir`, so
  reading it needs no permission; other agents may ask. Images are kept out of replay history; events reference them by index
  (`chat_image` command).
- **Image files in an answer** (`![…](/path/shot.png)`): the page can't load a path, least of all on
  a phone, so `chat_image_file` reads the file (up to 5 MB) with a command run where the agent runs
  (`Backend::launch`). So it works in every isolation, and shows only what the agent may read.
  `CHAT_PROMPT` tells agents about it. Web images load from their URL. Not checked: containers, sandboxes and SSH.
- **worki's MCP server**: chats get it like terminals do: Claude `--mcp-config`, Codex
  `-c mcp_servers.worki.*`, ACP `mcpServers` in `session/new` and `session/load`
  ([0017](0017-agents-delegate-through-worki-mcp.md)).
- **Stop**: close stdin, kill after `STOP_GRACE` (3 s) — an immediate kill would only stop
  `docker exec`/`sbx exec`, not the agent.
- **Agents that keep running** (kept-alive SSH chats, [0007](0007-remote-projects-over-ssh.md)):
  every user action is a `Call` that `perform` applies to the protocol, and the same code replays
  it from the chat's journal. Stopping such a chat only ends the local relay; closing it ends the
  agent on the host.

## Don't break

- Record `PermissionResolved` before sending the answer.
- No image data in the replay history.
- Never send a second ACP `session/prompt` while one runs.
- Chat stop closes stdin first (except for agents that keep running).
- A protocol's state must follow only from `start()`, its calls and the lines it parsed, so
  replaying the journal rebuilds it. New user actions go through `Call` and `perform`.
- Status for chats comes from events: waiting = an open Permission; working = User/UserRead until
  TurnEnded/Exited.
