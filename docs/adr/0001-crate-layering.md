# 0001 — Crate layering and service facade

Status: Accepted

## Context

worki is a Tauri 2 app (Rust + React). Domain logic in the Tauri crate can't be tested without a
window and ties every rule to IPC.

## Decision

| Crate | Owns |
|---|---|
| `crates/worki-core` | Projects, worktrees, git/GitHub, `.worki.toml`, SQLite store, settings, secrets scopes, prompts, launch command building. No Tauri dependency. |
| `crates/worki-isolation` | Isolation backends (none, macOS user, Docker, Podman, Apple containers, sbx, SSH), Keychain vault, command tracing + redaction. |
| `crates/worki-pty` | PTY `SessionHost`, activity scanner, chat host and per-agent chat protocols. |
| `crates/worki-app` | The backend without Tauri: commands, events, streams, the WebSocket server, scheduler, `activity::track` ([0021](0021-websocket-api.md)). |
| `crates/worki-server` | Headless binary: serves the UI and the WebSocket to a browser. |
| `src-tauri` | Desktop shell: window, menu, quit handling, native dialogs, dictation, openers. |
| `ui` | React + Tailwind frontend (see [0015](0015-frontend-ipc-and-state.md)). |

- `ProjectService` (`worki-core/src/service.rs`) is the single facade over the store, git, GitHub
  and isolation; Tauri commands call it and do little else.
- Commands return `CmdResult<T> = Result<T, String>`; blocking work runs through `blocking()` in
  `crates/worki-app/src/lib.rs`, which keeps the trace sink attached ([0014](0014-activities-and-tracing.md)).
- Commands are listed in `commands![…]`: the backend's in `crates/worki-app/src/lib.rs`, the
  desktop's in `src-tauri/src/lib.rs`.

## Consequences

- Rules are unit-testable with `cargo test --workspace`; real-engine tests are `#[ignore]`.
- There is no `worki-hook` crate and no `workid` daemon (both were in design.md; see
  [0009](0009-agent-status-in-band.md), [0010](0010-pty-sessions-in-process.md)).

## Don't break

- No `tauri` dependency in `worki-core`, `worki-isolation` or `worki-pty`.
- New domain behaviour goes into `ProjectService` (or below it), not into a Tauri command.
