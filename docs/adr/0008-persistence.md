# 0008 — Persistence

Status: Accepted

## Context

worki must reflect git's reality (worktrees made outside the app, deleted branches) and keep
settings simple to evolve.

## Decision

- **SQLite** (`rusqlite` bundled, WAL, foreign keys) at
  `~/Library/Application Support/worki/worki.db` (`worki-core/src/store.rs`, `paths.rs`).
- Tables: `projects` (with `run_as` = `ProjectIsolation` JSON and `remote` JSON), `settings`
  (key → JSON), and `jobs` and `job_runs` for scheduled jobs ([0020](0020-scheduled-jobs.md)). Everything else is a JSON value under a key listed in `service.rs`
  (`agents`, `isolation`, `openers`, `sshHosts`, `agentSessions`, `worktreeIsolation`,
  `snapshots`, `usedSnapshots`, `keepAwake`, `snapshotCleanup`, `projectEnvironments`, `pushSubscriptions`, …).
- **Migrations**: append-only `MIGRATIONS` array applied by `PRAGMA user_version`.
- `projects.kind` (`git` or `folder`, [0019](0019-plain-folder-projects.md)) is stored, since
  worki must not run git in a folder to find out.
- **Worktrees are discovered**, not stored: `git worktree list --porcelain`; a plain folder is
  its own only workspace. Extra facts live in
  git or the filesystem — base in `branch.<b>.workibase`, creation time from the admin dir's
  `commondir` mtime. Order: main checkout, then newest first.
- **Paths**: data dir `~/Library/Application Support/worki` (`worki-dev` for debug builds, so they
  run beside a release; their logs go to `io.fibe.worki.dev`); per project `projects/<slug>/`
  (`claude/`, `shared/`); per worktree `worktrees/<name>-<sha8>`; default worktree root
  `~/worki/worktrees/<project slug>` (outside the repo and outside TCC folders).
- **`.worki.toml`** in the repo shares `[worktree] base, setup` with the team
  (`deny_unknown_fields`). The project's own setup script wins over the file. Setup runs inside the
  worktree's isolation with `WORKI_ROOT_PATH`, `WORKI_WORKTREE_PATH`, `WORKI_BRANCH`; a failed setup
  doesn't fail worktree creation.
- UI-only preferences live in the frontend's persisted zustand store, not in SQLite
  ([0015](0015-frontend-ipc-and-state.md)).

## Changed

- Migration 4 added `jobs` and `job_runs`: runs grow with every scheduled run, which a JSON
  setting rewritten on each change handles badly ([0020](0020-scheduled-jobs.md)).

## Don't break

- Only append migrations; never edit a shipped one.
- No worktree table.
- Settings JSON must stay readable by older/newer shapes (serde defaults, aliases).
- Adding a `.worki.toml` key is a compatibility change (older worki rejects unknown keys).
