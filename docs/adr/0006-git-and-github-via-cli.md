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
- **Code an agent can change never runs as the user.** Hooks, and the config of repositories nested
  in a worktree, start programs. In a worktree with an isolated agent:
  - **commit** runs in its isolation (`IsolatedGit`), hooks included, once an agent may have worked
    there (`Backend::may_have_run_in`); without the engine it fails rather than run on the host.
    Name, email and `core.autocrlf` are carried over, a filter only the host has (Git LFS) is
    refused, and the host signs afterwards when `commit.gpgsign` is set;
  - **everything else** runs on the host without hooks when `core.hooksPath` is in the checkout
    (`hook_env`). `.git/hooks` is read-only for agents and still runs. Rebase isn't done inside,
    since the base may change the hooks, which are read-only there;
  - **nested repositories** are never entered: `SKIP_NESTED` on every `status` and `diff` of the
    files (`.gitmodules` overrides the setting), no autostash when there is one, and
    `gh pr create` runs in the git folder, since it calls `git status`.
  The user's own terminal and editor only have the read-only files
  ([0004](0004-container-isolation.md)).
- **PR worktrees**: a diverged local branch is backed up first, then `gh pr checkout` in a new
  worktree; forks included.
- The branch's base/target is stored in the repo's git config as `branch.<b>.workibase`, so it
  follows renames and deletes.
- Removing the main checkout is refused.

## Don't break

- Never run git outside `Host`, or `IsolatedGit` for commits.
- Every host-side `status` or `diff` that looks at a worktree's files passes `SKIP_NESTED`.
- Never run git in a plain-folder project ([0019](0019-plain-folder-projects.md)).
- Pushes keep `--force-with-lease --force-if-includes`.
- A failed rebase leaves the worktree as it was.
