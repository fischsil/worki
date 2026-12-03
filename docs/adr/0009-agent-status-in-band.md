# 0009 — Agent status travels in-band

Status: Accepted (replaces design.md §6 `worki-hook` + Unix socket)

## Context

"Needs you" is the main reason to use worki. A hook socket would need a path every isolation can
reach (other user, container, VM, SSH host) — not true in general. The terminal reaches them all.

## Decision

- Status travels through the session's own PTY as OSC escapes, parsed by
  `worki-pty/src/activity.rs`.
- **worki markers**: `OSC 777;worki;working|waiting|usage;…|state;…|mode;…`. Once seen, the session
  is `hooked` and output timing is ignored.
- **Claude terminals**: hooks are injected with `--settings <json>` (`claude_settings` in
  `worki-core/src/launch.rs`) — UserPromptSubmit, PreToolUse (AskUserQuestion = waiting),
  PermissionRequest, PostToolUse, Stop (+ usage), Notification — plus a statusLine that emits
  `state;` and then runs the user's own status line. The launch does
  `export WORKI_TTY="$(tty)"` before `exec`; hooks write to `$WORKI_TTY`, wrapped in tmux DCS
  passthrough when `$TMUX` is set.
- **Codex terminals**: a `notify` script passed with `-c` records the thread id and emits
  `777;notify;Codex;…`.
- **Fallback heuristics** for other agents: output within 1.5 s = working; output within 400 ms of
  typing = echo; BEL, `OSC 9;…` (not `9;4;` progress) or `OSC 777;notify;…` = waiting.
- Typed input clears "waiting"; escape-only input (focus, arrows, terminal replies) does not.
  Dismissing hides repeats until the agent works again.
- Chats derive status from protocol events instead ([0011](0011-chat-over-agent-protocols.md)).

## Don't break

- Never write into the user's (or agent user's) Claude settings files; inject with `--settings`.
- Status must work identically under every isolation, including tmux.
- Escape-only input must not clear waiting.
