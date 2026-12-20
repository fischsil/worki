# 0023 — New projects

Status: Accepted

## Context

Every project had to exist as a folder before worki could add it. To sketch something, the user had
to make a folder, run `git init` and commit something first. A browser or phone has no folder picker
at all ([0021](0021-websocket-api.md), [0022](0022-mobile-layout.md)).

## Decision

- **worki creates an ordinary git project from a name** (`ProjectService::create_project`,
  `worki-core/src/service/new_project.rs`): folder, `git::init`, then the same path as adding one.
  No new kind and no database column. Git, not a plain folder, because a folder can't become a git
  project in place ([0019](0019-plain-folder-projects.md)) and a sketch that grows needs worktrees.
- **It lives in `~/worki/<slug>`**, next to `~/worki/worktrees`, so `worktrees` is refused as a name.
  The typed name stays the project's name. Local only, and the folder isn't configurable.
- **`git::init` makes an empty first commit** on `main`, since a worktree can't start from a branch
  without commits. It skips signing and hooks: nothing is in it, and a signing prompt would hang.
  Without a git identity, creating fails and says how to set one.
- **A failed creation deletes the folder it made**, never one that was there before.
- **Removing such a project can delete it** (`delete_project`), off by default. Files go to the Trash
  (`worki_isolation::os::move_to_trash`), after the isolation cleanup. What can't be moved stays and
  is named in a warning.
- **The path decides what can be deleted** (`project_files`): a local project whose resolved folder
  sits directly in `~/worki`, and isn't the worktrees folder. Its worktrees go along only when they
  are under the project's worktree folder and git resolves them back to this repository, because
  projects with the same name share a worktree folder and an agent may be able to change git's list.
- **UI**: "New…" in the add menu and the welcome screen, "New project…" in the command palette. On a
  phone the New dialog starts with a choice, "Existing project" or "New". Once created, the
  project opens.

## Consequences

- User Isolation refuses the main checkout ([0003](0003-user-isolation.md)), so there a new project
  needs a worktree before an agent can start.
- A repository or folder the user puts in `~/worki` and adds can be deleted the same way.

## Don't break

- worki deletes a project's files only through `delete_project`, and only when the user asks.
- The core checks where the project is; the UI's check is not enough.
