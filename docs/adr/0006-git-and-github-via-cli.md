# 0006 — Git and GitHub via CLI

Status: Accepted (reverses design.md §1 "no writes to remotes")

## Context

libgit2's worktree support is partial, and the user's git config, hooks and credentials should
apply. The same code must work locally and on an SSH host.

## Decision

- **Git only through the `git` CLI, only through `Host`** (`worki-core/src/host.rs`,
  `enum Host { Local, Ssh(SshTarget) }`). `Host::git_output` runs `git -C <dir>` with
  `GIT_TERMINAL_PROMPT=0`, `LC_ALL=C` and `GIT_OPTIONAL_LOCKS=0` — the last because status polls
  would otherwise take `index.lock` and make a concurrent commit fail. Every process gets
  `kill_on_drop` and a null stdin and is traced.
- Tools like `gh` are resolved with `host_which` (the user's login-shell PATH, cached), because an
  app started from the Dock only has the system PATH.
- **GitHub through `gh`** with the user's own `gh auth login`; review threads via `gh api graphql`.
- **Writes to remotes are allowed** (always user-triggered):
  - push: `git push --force-with-lease --force-if-includes -u origin HEAD`;
  - create PR (pushes first), change PR base, `fetch --all --prune`;
  - rebase onto target: `rebase --autostash`; on conflict `rebase --abort` and return the
    conflicting files (the agent can be asked to resolve them).
- **Commit** commits only the picked files: `ls-files` → `add -A -- <known>` → `commit -- <files>`.
- **PR worktrees**: a diverged local branch is backed up first, then `gh pr checkout` in a new
  worktree; forks included.
- The branch's base/target is stored in the repo's git config as `branch.<b>.workibase`, so it
  follows renames and deletes.
- Removing the main checkout is refused.

## Don't break

- Never run git outside `Host`.
- Never run git in a plain-folder project ([0019](0019-plain-folder-projects.md)).
- Pushes keep `--force-with-lease --force-if-includes`.
- A failed rebase leaves the worktree as it was.
