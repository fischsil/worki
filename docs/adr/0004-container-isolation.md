# 0004 — Container isolation (Docker, Podman, Apple containers, sbx)

Status: Accepted

## Context

A VM/container boundary gives Linux toolchains and a real kernel/filesystem split. Four engines
share one implementation (`worki-isolation/src/container/`): Docker, Podman, Apple `container`,
and Docker Sandboxes (`sbx`, microVMs). The sbx spike is recorded in
[docs/plans/docker-sandbox-isolation.md](../plans/docker-sandbox-isolation.md).

## Decision

- **Cleaning up after itself is a key feature of worki.** Agents make many worktrees, and each
  environment and snapshot can take gigabytes, so whatever worki made and nothing needs anymore
  goes without the user asking, and deleting it must really free its disk space: environments with
  their worktree, leftover ones, unused snapshots, sbx's cached copies and old base images (below).
- **One environment per worktree**, created lazily in `grant_access`. Name:
  `worki-<slug≤30>-<fnv1a(worktree path) & 0xffffff>`.
  - Docker/Podman/Apple: `run -d … sleep infinity`, label `worki.workdir=<worktree>`.
  - sbx: `create … shell <mounts>` (always the `shell` kit; agents are installed on first use,
    because sbx's agent kits' proxy would override the account login), then `exec name true`.
- **Same-path mounts**: everything is mounted at its host path, so git worktree pointers and paths
  in agent output match the host. On Windows `container_path` maps `C:\x` to `/c/x`, Git Bash's
  spelling: mounts, `-w`, the agents' folder variables and what `made_with` compares use it,
  and `Isolation::agent_path` gives callers the same path (ACP `cwd`, trust entries, the resume
  command). The pinned `<wt>/.git` and `admin/gitdir` are copies with the path rewritten.
  Relative pointers (`git worktree add --relative-paths`) were rejected: they set
  `extensions.relativeWorktrees`, and git before 2.48 (Debian's, Apple's) then refuses the
  whole repository. sbx mounts at the host path only, so it is off on Windows
  (`os::DOCKER_SANDBOXES`).
- **`.git` layering for a linked worktree** (order is load-bearing, covered by a test):
  1. worktree rw; 2. `.git` ro; 3. rw on top: `.git/{objects,refs,logs}` and the worktree's admin
  dir; 4. ro pinned on top: `<wt>/.git`, `admin/gitdir`, `admin/commondir`,
  `admin/config.worktree`; 5. the protected paths, below.
  For the main checkout, `.git` stays writable but `hooks`, `info`, `modules`, `worktrees`,
  `config`, `config.worktree` and `commondir` are ro (pre-created so the agent can't create them).
  `commondir` holds `.`, which git treats like having none; another path there would make your own
  git read its config and hooks from that folder, so anything else is reset. `.git` is its own
  mount, so it can't be renamed. A plain-folder project is one rw
  mount, with nothing created in it (`workspace_mounts`, [0019](0019-plain-folder-projects.md)).
  Apple `container` can't mount a ro file over a rw folder, so it gets pinned copies under
  `<data>/pins/<name>`, like rewritten pointers on Windows. Missing mount sources are re-created before start (git deletes
  `.git/worktrees` with the last linked worktree).
- **Protected paths** (`git::runs_commands_from`, `Workspace::protected`): the folder of
  `core.hooksPath` (for husky's `.husky/_`, all of `.husky`) and included config files, when they
  are in the checkout. Your own git runs commands from them, so they are ro in every isolation,
  created when missing, and refused when they go through a link. The folders on the way to them are
  mounts of their own, so they can't be renamed. A hook can still run project files the agent
  writes (`lint-staged`), and repositories nested in the checkout aren't covered.
- **Planted config** (`git::refuse_planted_config`): a `config.worktree` with content while
  `extensions.worktreeConfig` is off stops the start, since git would use it once that is on.
- **Launch**: `<engine> exec [-it|-i] -w <cwd> -e IS_SANDBOX=1 -e KEY… <name> bash -l[c] <cmd>`.
  Values stay in the CLI's own environment (`-e KEY` without value). `IS_SANDBOX=1` lets Claude
  Code skip permission prompts as root. Engines are found in `/opt/homebrew/bin`, `/usr/local/bin`,
  then the login-shell PATH.
- **Drift**: path-only env set at create (agent folders such as `CLAUDE_CONFIG_DIR`/`CODEX_HOME`, login dirs, `WORKI_PROJECT_DIR`,
  `WORKI_RESOURCES`, and `WORKI_PROTECTED`, a hash of the protected paths and the main checkout's layout) is read back (`made_with`) and compared with `MadeWith::of(ws)`; a mismatch is
  handled per `Outdated` ([0002](0002-pluggable-isolation-backends.md)).
- **Lifecycle**: environments keep running when worki quits unless `stop_on_quit`
  (`shutdown` → `stop`), and then only the ones this process created or started, so a debug build
  and a release don't stop each other's. Removing a worktree calls `release` (+ `release_everywhere` across running
  engines); removing a project calls `forget_project` for everything under its repo/worktree root.
- **Snapshots**: sbx `template save`, others `commit`; the result becomes the isolation's
  image/template for new worktrees. An optional cleanup script runs before saving.
- **Unused snapshots are deleted** (`abandoned_snapshots`, run at start and after commands that
  can end a use): ones worki saved (`snapshots`), a setting or job once started from
  (`usedSnapshots`), and none does now. A snapshot never used stays, since it was saved to be
  picked later. An engine that is off, or refuses because a container still uses the image, is
  tried again next time.
- sbx caches every template a sandbox starts from as `sandbox-kit-assembled:<hash>`. Neither
  existing nor new sandboxes need a snapshot's copies (sbx 0.51), and they keep its disk space in
  use, so worki removes them after creating a sandbox from it and before deleting it.
- sbx keeps every base image it pulled for a sandbox without a snapshot, about 1 GB each, and
  `template ls` hides them. worki remembers the one it used last (`sbx-base` in its data folder)
  and removes it once a new sandbox gets a newer one. Older ones it didn't record stay.
- **Leftover environments**: at start and once a day, `release_missing_worktrees` removes the
  `worki-*` ones whose worktree folder is gone. Not when its parent is gone too (an unmounted
  drive), or when it is the folder of a project worki still lists.
- **Shared project folder** (opt-in): `projects/<slug>/shared` mounted at `/worki/project`
  (`$WORKI_PROJECT_DIR`).
- **Resources**: `--cpus`, `-m Ng`; project overrides global; Apple defaults to 4 GB.
- **Image**: `worki-agent.Containerfile` (Alpine, git, gh, ripgrep, Claude binary verified against
  the release manifest's sha256), tagged `worki-agent:1`.
- Throwaway sign-in containers are named `workiaccount-<pid>-<n>` (not `worki-`, so they aren't
  listed as a worktree's; sbx allows no underscore) and removed on drop. Off the
  Mac, sign-ins run on the host instead ([0012](0012-claude-accounts.md)).
- **Linux**: agents still run as root inside, so file ownership on the host depends on the
  engine. Rootless Docker and Podman (Podman's default) map container root to the user; Docker
  running as root makes the agents' files root's, which the doctor's `rootless` check reports.
  worki doesn't run containers as the user's UID, because the image, the agent installers and
  `HOME` all assume root. Podman runs natively (no `podman machine`); Apple containers are
  macOS-only.
- **SELinux**: Docker and Podman containers run with `--security-opt label=disable`, as toolbox
  and distrobox do. Under enforcing SELinux (Fedora, RHEL) a container can't read or write
  unlabelled mounts; `:z` would relabel the worktree, `.git` and agent folders on the host for
  good. The cost: a process that escapes the container isn't held to `container_t`, and worki's
  containers aren't kept apart by MCS categories; namespaces and rootless mapping still apply.

## Don't break

- Anything new that worki leaves on an engine needs a way to go away again. Check that the space
  is freed: sbx frees none when only the template is removed.
- Only environments named `worki-` (and `workiaccount-` throwaways) are ever listed, stopped or
  removed. Everything else belongs to the user.
- Only delete a snapshot automatically if worki recorded saving it. A `worki-` name isn't proof: a
  debug build and a release share the engines but not their settings.
- Of sbx's cache, only remove copies of the snapshot at hand and the base worki recorded; other
  entries can be the user's.
- `.git` config, hooks, pointer files and protected paths stay read-only inside; keep the mount order and its test.
- Mount at the same path, or at its `container_path` on Windows.
- Secret values never in argv.
