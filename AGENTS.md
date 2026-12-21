# worki

Instructions for coding agents. Humans: see [CONTRIBUTING.md](CONTRIBUTING.md).

Tauri 2 app for macOS and Linux (Rust + React) that runs coding agents in git worktrees, each in an
isolated environment. The backend is `crates/worki-app`; `src-tauri` is the desktop window and
`crates/worki-server` serves the same UI to a browser (ADR 0021). Linux specifics: ADR 0016.

## Architecture

Read [docs/adr/README.md](docs/adr/README.md) before changing anything; open the ADRs your change
touches. They override [docs/design.md](docs/design.md), which is a historical draft. If you change
a decision, update its ADR in the same change.

Rules that are easiest to break:

- Secret values never go in argv or traced command lines (ADR 0005).
- All git goes through `Host` (`GIT_OPTIONAL_LOCKS=0`); never shell out to git directly (ADR 0006).
- Agent processes only start via `Backend::launch`; no per-mechanism special cases in callers (ADR 0002).
- `.git` config, hooks and pointer files are never writable by an agent (ADR 0003, 0004).
- worki only touches containers/sandboxes named `worki-*` (ADR 0004).
- Claude settings are injected with `--settings`; never write the user's settings files (ADR 0009).
- SQLite migrations are append-only; worktrees are discovered, not stored (ADR 0008).
- `ui/src/lib/api.ts` is the only `call` site; commands use `#[worki_macros::command]`, are listed in
  `commands![…]` and need a demo mock (ADR 0015, 0021).
- OS-specific code goes in a per-OS `platform` file; branch on an `os` fact, never on
  `not(target_os = "macos")` (ADR 0018).

## Checks

Run `pnpm check` (`scripts/check.sh`) before you call a change done. It runs fmt, typecheck,
lint, clippy with `-D warnings` and the tests, as CI does.

A source file has at most 500 lines of code, tests excluded (`.oxlintrc.json`,
`scripts/check_file_length.sh`). Split a file instead of raising the limit.
