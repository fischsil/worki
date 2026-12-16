# 0019 — Plain-folder projects

Status: Accepted

## Context

Not every folder an agent should work in is a git repository: notes, documents, data, scratch
work. worki required one (`git::main_checkout` failing meant "not a repo"), and all its
protections assume `.git` exists: containers pin `.git` parts read-only, User Isolation layers
ACLs on `.git` and refuses the main checkout.

## Decision

- **A project has a kind**, `ProjectKind::{Git, Folder}` (`worki-isolation/src/lib.rs`,
  re-exported by `worki-core`), stored in the `projects.kind` column (migration 3, default `git`).
- **Kind is decided once, when the project is added.** `git::main_checkout` returns `None` when
  git says "not a git repository" or the host has no git (not found, exit 127, the macOS stub);
  other failures (missing folder, dubious ownership) stay errors. Then one shell script
  (`PLAIN_FOLDER_SCRIPT`, no git needed) refuses the folder when it or a folder above it has a
  `.git`, so a repository never passes for a folder, even one git rejects or a host without git
  can't read. It also refuses the home folder and any folder that holds it, since every
  isolation would then open the whole home to the agent. A repository is always added as `Git`.
  User Isolation needs no git on the machine for folder projects.
- **Kind is stored, not detected again.** An agent in a folder can create `.git` with hooks or
  `core.fsmonitor`; if worki then ran git there, that code would run as the user. So worki never
  runs git in a `Folder` project: `ProjectService::git_host` and `git_project` return
  `Error::NotGit` for every git and `gh` call, before any command runs. There is no way to turn a
  folder into a git project in place; remove it and add it again.
- **One workspace.** `list_worktrees` returns one synthetic `Worktree` for the folder
  (`is_main: true`, no branch, empty `head`), so sessions, isolation choices, terminals and
  delegation work unchanged. `worktree_root` is the folder itself. No worktrees, branches,
  diff, commit, pull requests or setup script.
- **Every isolation works**; each backend branches on `Workspace::kind` (ADR 0002):
  - containers and sbx mount the folder writable as it is and create nothing in it;
  - User Isolation grants the agent and the user full access to the folder, confined like a
    worktree; the main-checkout refusal does not apply, since there is no `.git` to layer. On
    Linux, `grant_folder` records the folder (`<data>/user-isolation/<user>.folders`) and
    bubblewrap binds a recorded folder back in under the hidden home. The record decides, not a
    `.git` in the folder: the agent could plant one that points the bind at your home;
  - the doctors check the folder instead of `.git` (User Isolation) or of the repository (SSH);
  - SSH and None need nothing else.
- **UI** gates on `Project.kind`, not on `isMain`: git queries are disabled, the changes panel,
  "New worktree", "Fetch" and pull request sections are hidden.

## Consequences

- A folder that later gets `git init` stays a `Folder` project in worki. Git the user runs there
  themselves (a shell prompt that shows git status, an editor) can run hooks or `core.fsmonitor`
  an agent wrote. worki can't prevent that; it only never runs git there itself.
- Older worki can't read projects of kind `folder` correctly (it ignores the column and treats
  them as repositories; git calls then fail).

## Don't break

- Never run git or `gh` for a `Folder` project.
- Never re-detect the kind from the file system after the project is added.
- Container and User Isolation create nothing (no `.git` skeleton) in a folder project.
- Never accept the home folder, or a folder holding it, as a folder project or a bubblewrap bind.
