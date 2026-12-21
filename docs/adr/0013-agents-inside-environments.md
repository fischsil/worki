# 0013 — Agents installed inside environments

Status: Accepted. The `agy` installer is **work in progress** (untracked `agy-install.sh`).

## Context

Host binaries are macOS (useless in Linux containers) and live in the human's home (unreachable
for the agent user). Agents must also start without interactive trust prompts.

## Decision

- **Agent catalog**: `AgentProfile{id,name,command,install}` (`worki-core/src/model.rs`); defaults
  claude, codex, agy, grok, opencode. The executable (first word of `command`) drives every per-agent branch
  (`ChatAgent::of`, kits in `worki-core/src/agents.rs`).
- **Install on first use** in the environment (`ensure_agent`): `known_installer` gives Claude's
  installer, Codex's `install.sh`, and `agy-install.sh` (release manifest, sha512-verified, into
  `~/.local/bin`, no shell-profile edits), and xAI's `install.sh` for Grok (into `~/.grok/bin`,
  linked into `~/.local/bin`, which is on `PATH` while it runs), and OpenCode's `install`
  script with `--no-modify-path` (into `~/.opencode/bin`, linked into `~/.local/bin`). Backends without install support offer "Use my
  installation" (`share_host_executable`).
- **Trust prompts** are pre-answered by writing each agent's own config through the backend's
  `read_home_file`/`write_home_file`. Grok keys a linked worktree's trust on the main checkout,
  so its `trusted_folders.toml` gets both. OpenCode asks no trust question (`trust: None`).
- **Image**: containers start from `worki-agent:1` ([0004](0004-container-isolation.md)); sbx uses
  the `shell` kit.
- **YOLO** is just a flag in the profile command (`--dangerously-skip-permissions`, Codex's bypass
  flag, OpenCode's `--auto`); the UI toggles it and shows a badge.
- **OpenCode** runs with `--standalone` in terminals, continued conversations, delegates and
  deletes. Without it OpenCode 2 hands the work to its shared background server, which ignores
  the caller's env: worki's instructions, MCP server and permissions would be lost, and tools would
  run outside the worktree's environment. `opencode acp` runs its own server already.
- **Remote Control** is a global setting per agent (Claude Code, Codex chats, Antigravity
  terminals as `agy --remote-control`, left out with a Gemini API key); Claude's is off
  when signed in with a token.

## Don't break

- Installers must not need root and must install into the user's home.
- Verify downloaded binaries against the vendor manifest's checksum.
