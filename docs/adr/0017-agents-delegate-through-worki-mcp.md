# 0017 — Agents delegate tasks through worki's MCP server

Status: Accepted. Tried in the app: a Claude chat in an sbx sandbox running agy. Docker, None and
SSH, cancelling a run and other projects are untried.

## Context

Told to "do X with agy", Claude has no way to reach another agent and reads "agy" as a person. Agents
only take new tools as MCP servers they start themselves, inside their own environment. Only worki
can start an agent in another worktree's or project's environment (`prepare` + `Backend::launch`).
A host socket or port isn't reachable from every isolation ([0009](0009-agent-status-in-band.md)).

## Decision

- **`run_agent(agent, task, project?, worktree?)`**: runs another agent headless on a
  task and returns its final answer. The target defaults to the caller's worktree.
- **The link is two named pipes per session**, `$HOME/.worki/mcp/<session id>/{up,down}` inside
  the environment. worki holds one end with `mcp_link_command`, a `sh` it starts with
  `Backend::launch` before the agent launches. The agent's MCP server is `MCP_SERVER_COMMAND`, a
  `sh` one-liner that joins the pipes and finds them by `$WORKI_SESSION_ID`. No binary, no port,
  no token. A request on a session's pipes can only come from that session.
- **worki speaks MCP on its end** (`worki-pty/src/mcp.rs`). `initialize` is answered at any time,
  so an agent that restarts its server reconnects. Each call runs on its own thread.
- **Delegates** (`crates/worki-app/src/delegate.rs`) go through `prepare` and `delegate_request`.
  Claude (`-p --output-format stream-json`) and Codex (`exec --json`) print a JSON line per step,
  which `delegate/output.rs` reads the answer from. `agy -p`, `grok -p` and `opencode run` print
  only their final answer. Their autonomy follows the target's isolation, the same as Codex chats: confined
  skips permissions, None may only edit. `opencode run` turns down what would need asking, so on
  None a `permission` config in `OPENCODE_CONFIG_CONTENT` makes bash and web fetches ask; confined
  delegates set it to `{}` so they don't inherit their caller's config.
  A `sh` wrapper kills the agent when its stdin closes, which worki does on cancel, when the
  caller's session ends and after `DELEGATE_MAX_RUN_SECS`. That is below the callers' MCP tool
  timeouts (`MCP_TOOL_TIMEOUT_SECS`).
  An agy or Grok delegate that asks for a sign-in on stderr (it waits for a browser login) is
  stopped at once with the chat's sign-in hint.
- **Progress**: while a delegate runs, worki reports its latest step, at most every 2 s, to two
  places: as MCP `notifications/progress` for callers that send a `progressToken`, and as a
  `ToolProgress` event in the caller's chat. The chat needs its own path because Claude's
  stream-json and Codex's app-server drop MCP progress. The event names the tool call by the id
  the caller passes in `_meta` (`claudecode/toolUseId`, Codex `callId`). ACP callers pass none, so
  their chats show no steps. agy, Grok and OpenCode delegates only report that worki gets their
  environment ready. `run_expert` reports nothing: its chat is open beside the caller's.
  `run_workflow` reports the step it is at, and when that step needs the user.
- **Targets**: the caller's own project, any worktree. Another project only if it lets the
  caller's project in under "Agents from other projects may run tasks here"
  (`ProjectEnvironment::delegation`): no other project (the default), every project, or only the
  projects it names.
- **`run_expert(expert, task)`** and **`list_experts`** run one of the user's experts in the
  caller's worktree and name them (ADR 0024). Unlike `run_agent`, an expert runs as a chat, so it
  gets the expert's model, effort and read-only mode; the tool returns the chat's final message.
- **`run_workflow(workflow, input?)`** and **`list_workflows`** do the same for the user's workflows
  (ADR 0024). The tool returns the last final message of a step.
- **`list_projects`** lists the projects and worktrees `run_agent` can reach, read when it's
  called, so it follows worktree and access changes during a session. `ORCHESTRATOR_PROMPT`, which
  every caller gets, says other projects' code is only reachable through an agent there and to call
  `list_projects`. That sentence is what makes agents look: with the list only in a tool
  description, which Claude loads on demand, Claude said it couldn't see another project's code.
- **Subagents before self-delegation**: `ORCHESTRATOR_PROMPT` and `run_agent`'s description tell
  the caller to use its built-in subagents for a task in its own worktree that doesn't need a
  different agent. They run in the caller's session with its permissions, and the chat can show
  their steps. This is guidance only: worki doesn't refuse a caller running its own agent, as not
  every agent has subagents and another worktree or project needs `run_agent`.
- **Callers**:
  - Claude, chat and terminal: `--mcp-config` and `MCP_TOOL_TIMEOUT`.
  - Codex, chat and terminal: `-c mcp_servers.worki.*`.
  - agy: instructions only come from files, so its command writes them into
    `$HOME/.worki/mcp/<session id>/agy/.agents/` and passes that folder with `--add-dir`
    (`agy` and `agy acp` both load `AGENTS.md` and `mcp_config.json` from an added folder). Its
    `--settings` rejects `mcpServers`, and its other sources (`~/.gemini/config`, plugins) are
    the user's own.
    - chat: `AGENTS.md` holds the chat prompt; the server comes through ACP `mcpServers`.
    - terminal: `AGENTS.md` and `mcp_config.json`.
  - Grok, chat only: ACP `mcpServers` and the prompt in `_meta.rules`. Its terminal takes MCP
    servers only from config files, so it runs without worki's server.
  - OpenCode: `OPENCODE_CONFIG_CONTENT` names an `AGENTS.md` in
    `$HOME/.worki/mcp/<session id>/opencode/` and sets `experimental.mcp_timeout`.
    - chat: `AGENTS.md` holds the chat prompt; the server comes through ACP `mcpServers`.
    - terminal: `AGENTS.md` holds `ORCHESTRATOR_PROMPT`; the config adds the server under `mcp`.
  - Every caller gets `ORCHESTRATOR_PROMPT`.
- **Approval follows the caller's permission mode.**
  - Codex refuses MCP tools that need approval when it runs without approvals. So a confined Codex
    chat, or a Codex profile with `--yolo` or `-a never`, gets `run_agent` approved up front.
  - Other Codex callers ask through `mcpServer/elicitation/request`, shown as a Permission card.
    Approving the tool in a `-c` override of the server works; a `config` override in
    `thread/start` replaces the whole server entry instead.
  - agy asks like for any tool (ACP `session/request_permission` in chats). Its tool is named
    `mcp_worki_run_agent`.

## What the agents do (learned by trying them)

- **Claude** names the tool `mcp__worki__run_agent`.
- **Codex** names it `worki.run_agent`.
  - It passes MCP servers only the variables in `env_vars`.
  - `codex exec` waits on stdin, so delegates get `</dev/null`. With `--json` the last
    `agent_message` is the answer.
  - Without approvals, an MCP tool is approved only by
    `default_tools_approval_mode="approve"`; `"auto"` still refuses.
- **agy** names the tool `mcp_worki_run_agent`; in ACP it's a tool call of kind `other` with
  `rawInput`.
  - `-p` takes the prompt as its value, so flags go before it.
  - Headless, it denies MCP tools unless `--dangerously-skip-permissions` or a
    `permissions.allow` rule allows them.
  - It passes its environment to MCP servers from `mcp_config.json`, but an ACP `session/new`
    passes none, so worki gives the server `WORKI_SESSION_ID` there.
  - It loads `AGENTS.md` from an added folder's `.agents/`, not from `.agents/rules/`.
  - Not signed in, it prints a Google sign-in URL, waits 60 s and fails with "authentication
    timed out".
  - `--mode auto` isn't available to every account.
- **`sbx exec` and `docker exec`** return only once every process holding the run's output has
  closed it. Killing a subshell leaves its children running, so the wrapper kills its watcher's
  `cat` itself. A leftover `cat` was why delegates in sandboxes never returned.

## Consequences

- One MCP client per session. A delegate is only visible in its tool call; no tab opens. The
  chat shows the delegate's icon and latest step while it works.
- A delegate acts with the target's isolation, secrets and accounts. That's why other projects
  must opt in.
- A Codex chat in None isolation switched to the `never` policy can't run `run_agent`.
- An agy terminal sees worki's folder as part of its workspace.
- How long agy waits for an MCP tool is unknown, so a long run from an agy caller may be cut off
  before `DELEGATE_MAX_RUN_SECS`.

## Don't break

- No host socket and no binary in environments.
- The link is up before the agent launches.
- Delegates never get the MCP config, so delegation doesn't recurse.
- Other projects only when they let the caller's project in.
- A delegate is killed when its caller goes away; a workflow run is stopped.
- Once the agent ends, nothing in the delegate's wrapper holds its output open: `sbx exec` and
  `docker exec` only return when all of it is closed, and worki closes stdin only after that.
- No secrets in `--mcp-config` / `-c` / agy's `mcp_config.json`.
- Never write the user's `~/.gemini` for agy.
