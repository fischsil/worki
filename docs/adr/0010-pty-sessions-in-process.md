# 0010 — PTY sessions live in the app process

Status: Accepted (design.md §9 `workid` daemon not built)

## Context

Agents should keep running while the user switches worktrees, and pick up their conversation after
a restart. A separate daemon would add a process, a socket protocol and update headaches.

## Decision

- `SessionHost` (`worki-pty/src/lib.rs`) spawns with `portable_pty`; one reader and one waiter
  thread per session, one global activity ticker (500 ms).
- No time-based batching: the reader takes up to 64 KB reads and immediately pushes them to the
  replay buffer, the sinks and the activity scanner.
- **Replay buffer**: `REPLAY_BYTES` = 4 MiB. Terminal trimming moves the cut to the next `\n`;
  chat trimming cuts at whole JSON lines. `attach` sends the snapshot and registers the live sink
  under one lock.
- **IPC**: `attach_session` streams `Channel<InvokeResponseBody::Raw>` (raw bytes; JSON lines for
  chats). Low-rate state goes out as the `session-changed` event.
- **Kill**: `ChildKiller::kill()`; `close` = kill + forget; a forgotten session's exit isn't
  reported.
- **Quit**: the window stays up, `app-quitting` is emitted, every session is killed, and
  environments stop only if `stop_on_quit` ([0004](0004-container-isolation.md)).
- **Restart continuity**: saved sessions (`agentSessions` setting) are restored once per process
  under the same id; the agent resumes its own conversation (Claude `--session-id` = worki session
  id, `--resume` once a transcript exists; Codex thread id recorded by its notify script). Saved
  sessions are forgotten on kill/close and when their worktree is removed or re-created.
- Remote sessions survive via tmux instead ([0007](0007-remote-projects-over-ssh.md)).
- `run_captured` / `run_interactive`: throwaway PTYs for tools that need a terminal (sign-ins,
  `claude setup-token`).

## Don't break

- Snapshot + live registration under one lock (no lost or duplicated output).
- The worki session id is the agent's conversation id for Claude; don't decouple them.
