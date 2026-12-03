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
- Default worktree root on the host: `$HOME/worki/worktrees/<slug>`.
- Doctor checks: connect, git, tmux, repo.

## Consequences

- Remote sessions are `resumable`; chats are not ([0011](0011-chat-over-agent-protocols.md)).
- No isolation beyond the remote user; the host is trusted.
