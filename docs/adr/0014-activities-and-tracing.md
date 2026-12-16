# 0014 — Activities and command tracing

Status: Accepted

## Context

worki does a lot behind the user's back (git, docker, sbx, ssh, setup scripts). Principle:
nothing happens out of sight, and nothing blocks the UI.

## Decision

- Long operations run in `activity::track(app, title, scope, |log| …)` (`crates/worki-app/src/activity.rs`):
  emits `activity` and `activity-log` events, keeps the last 50 activities (500 lines each, running
  ones never evicted), and a drop guard marks it finished ("Stopped.") if the future is dropped.
  `log.fail()` marks failure while the result still succeeds (e.g. a failed setup script).
- Dialogs close as soon as the user confirms; the work continues in the background and failures
  show in the Activity panel.
- **Every command is recorded**: `trace::scope` sets a task-local sink, `trace::carry` passes it
  into `spawn_blocking`; `Command::traced()` / `Host::run` report each command line.
- **Redaction** (`worki-isolation/src/trace.rs`): in `NAME=value` args, the value is hidden when NAME
  contains TOKEN, KEY, SECRET, PASSWORD, PASSWD or CREDENTIAL; lines are capped at 400 chars.
- **Log file** (`crates/worki-app/src/logging.rs`): `tracing` goes to stderr and to a daily file
  `worki.<date>.log` in Tauri's `app_log_dir` (`~/Library/Logs/io.fibe.worki`,
  `~/.local/share/io.fibe.worki/logs`), seven files kept; Help › Show Log Folder opens it. Each
  activity writes its start, steps, commands (already redacted) and end there. Command output
  (`Stdout`/`Stderr` lines) stays out: it can hold anything, and the file outlives the session.
  `WORKI_LOG` takes an `EnvFilter` (default: `info` for worki's crates, `warn` for the rest).
  Panics are logged too.

## Don't break

- Every crate-internal `Command` goes through `.traced()` (or `Host`).
- Blocking work inside a tracked operation is wrapped in `trace::carry`.
- Long operations go through `track`, not a blocking command the UI awaits.
- Nothing unredacted and no command output goes to the log file.
