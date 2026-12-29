# Architecture Decision Records

The decisions worki is built on, as the code implements them. Read the ones that touch your
change before you start. When code and an ADR disagree, fix one of them in the same change.

[docs/design.md](../design.md) is the original draft. It is kept for history; where it conflicts
with an ADR, the ADR wins.

Format: Context → Decision → Consequences → **Don't break** (invariants a change must keep).
Reference files and symbols, not line numbers. To change a decision, edit its ADR and say why
under a "Changed" heading, or add a new ADR and mark the old one superseded.

| # | Decision | One-line rule |
|---|---|---|
| [0001](0001-crate-layering.md) | Crate layering and service facade | Domain logic in `worki-core`, no Tauri there; `ProjectService` is the only entry point |
| [0002](0002-pluggable-isolation-backends.md) | Pluggable isolation backends | Every process an agent runs goes through `Backend::launch`; callers never special-case a mechanism |
| [0003](0003-user-isolation.md) | User Isolation (agent user + ACLs; bubblewrap on Linux) | Group-based sudoers, own primary group, never the main checkout; pointer files read-only |
| [0004](0004-container-isolation.md) | Container isolation (Docker, Podman, Apple, sbx) | Same-path mounts, `.git` config/hooks/pointers read-only, only `worki-*` touched; worki cleans up what nothing needs anymore |
| [0005](0005-secrets.md) | Secrets | One vault item (Keychain, or Secret Service on Linux), scoped keys, values never in argv |
| [0006](0006-git-and-github-via-cli.md) | Git and GitHub via CLI | All git through `Host`; `gh` for GitHub; push only with lease |
| [0007](0007-remote-projects-over-ssh.md) | Remote projects over SSH | `Host::Ssh` for git, `Isolation::Ssh` for sessions, tmux keeps them and chats alive |
| [0008](0008-persistence.md) | Persistence | Two SQLite tables, JSON settings keys, append-only migrations, worktrees discovered |
| [0009](0009-agent-status-in-band.md) | Agent status travels in-band | OSC markers through `$WORKI_TTY`; Claude hooks via `--settings`; no hook socket |
| [0010](0010-pty-sessions-in-process.md) | PTY sessions live in the app | 4 MiB replay, raw-byte channel, restart = saved sessions + agent resume |
| [0011](0011-chat-over-agent-protocols.md) | Chat over the agents' JSON protocols | One `ChatEvent` model, one `ChatProtocol` per agent, same launcher as terminals |
| [0012](0012-claude-accounts.md) | Claude accounts | Own `CLAUDE_CONFIG_DIR` per project, only the login is shared, `/login` off |
| [0013](0013-agents-inside-environments.md) | Agents installed inside environments | Installers into the user's home, trust pre-answered, `worki-agent` image |
| [0014](0014-activities-and-tracing.md) | Activities and command tracing | Long work runs in `activity::track`; every command is traced, secrets redacted; a daily log file without command output |
| [0015](0015-frontend-ipc-and-state.md) | Frontend, IPC and state | `api.ts` is the only `call`; TanStack for backend state, zustand for UI; demo mocks |
| [0016](0016-release-and-ci.md) | Release, versioning and CI | Tag = version in three files; macOS and Linux packages; fmt, clippy `-D warnings`, tests, typecheck |
| [0017](0017-agents-delegate-through-worki-mcp.md) | Agents delegate through worki's MCP server | Per-session pipes joined by worki's own process; delegates via `prepare` + `Backend::launch`; other projects opt in |
| [0018](0018-platform-layer.md) | Platform layer | One `platform` module per OS concern, picked by `cfg_attr(path)`; no `not(macos)`; UI reads `PLATFORMS` |
| [0019](0019-plain-folder-projects.md) | Plain-folder projects | Kind stored at add time; never run git in a folder; every isolation, one workspace |
| [0020](0020-scheduled-jobs.md) | Scheduled jobs | worki schedules, runs are ordinary chats via `start_chat`; `jobs`/`job_runs` tables; app-only, no daemon |
| [0022](0022-mobile-layout.md) | Mobile layout (**work in progress**) | One UI, a mobile shell below 768 px: inbox home, one screen at a time; a phone never resizes a PTY |
| [0023](0023-new-projects.md) | New projects | A name becomes a git project in `~/worki`; only projects there can be deleted from disk, to the Trash |
| [0024](0024-workflows-and-experts.md) | Workflows and experts (**work in progress**) | Personal YAML workflows and SKILL.md experts in `~/.worki`, found by name; each step is a chat via `start_chat` |

ADRs marked **work in progress** describe uncommitted code and may still change.
