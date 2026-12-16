# 0007 — Remote projects over SSH

Status: Accepted

## Context

Some repos live on a dev box. Agents there should survive a dropped connection or a worki restart.

## Decision

- A project with `remote` set uses `Host::Ssh` for all git/`gh`/file work and always resolves to
  `Isolation::Ssh` for sessions. SSH hosts are saved once (`sshHosts` setting) and shared.
- Remote commands: `/usr/bin/ssh … sh -c '<script>' _ args` with shell quoting; exit 255 = SSH
  failure. Connections share `ControlMaster` / `ControlPersist=600` at `~/.ssh/worki-%C`;
  non-interactive runs use `BatchMode` unless a password is stored, which reaches ssh through an
  `SSH_ASKPASS` helper.
- Env (incl. secrets) goes over stdin into `~/.worki/env/<rand>` (umask 077), sourced and deleted
  by the remote script ([0005](0005-secrets.md)).
- **keep_alive**: interactive sessions run in tmux on a private socket (`tmux -L worki`), named
  `worki-<session id>`, tagged with `@worki_worktree`, `@worki_title`, `@worki_profile` so worki
  rediscovers and re-attaches them. worki writes its own tmux.conf and installs tmux with the host's
  package manager if missing. Closing a session kills its tmux session.
- **keep_alive chats**: a chat's agent runs in tmux too (tagged `@worki_kind chat`), but its
  JSON stream never goes through the pane: a PTY would mangle long lines. A wrapper in
  `~/.worki/chats/<id>/` feeds the agent from the FIFO `in`, which it also holds open for
  writing, so the agent never reads an end of input; stdout goes to `out`, stderr to `err`, the
  exit code to `exit`. worki talks to it through one non-interactive ssh per connection
  (`chat_attach_launch`): it prints `worki-chat-size <bytes>`, then all of `out` from the start,
  and copies stdin into `in`. It exits with the agent's code (255 mapped to 1), so exit 255 means
  the connection was lost. worki journals each call it makes to the chat's protocol locally
  (`<data dir>/chats/<id>.jsonl`, with how much output it had read). On restart or Reconnect, a
  fresh protocol replays the journal against the output from the start, without sending
  `start()` again or replies it already sent, and so catches up with the agent; changes are not
  reported until it has. The journal keeps the `start()` lines: if the protocol now starts
  differently (ids would no longer match), worki doesn't attach. A chat whose agent, tmux session
  or journal is gone, or that can't be attached to, is ended on the host and resumed as before.
  When the host can't be reached, nothing is ended or deleted, so a later try can still attach.
  Closing a chat, also through `close_sessions`, ends its agent on the host; quitting worki
  doesn't.
- Default worktree root on the host: `$HOME/worki/worktrees/<slug>`.
- Doctor checks: connect, git, tmux, repo.

## Consequences

- Remote sessions and kept-alive chats are `resumable`. A turn that runs while worki is gone
  finishes, and worki shows it when it attaches again ([0011](0011-chat-over-agent-protocols.md)).
- A chat's history after a restart comes from the journal replay, not the transcript, so it
  matches what worki showed. Events replayed get the time of the replay.
- `out` on the host grows for the chat's life, and every attach reads it from the start.

## Changed

- Chats in kept-alive projects used to stop with worki and be resumed from the transcript,
  which lost a turn in progress. They now run in tmux like terminals.
- No isolation beyond the remote user; the host is trusted.
