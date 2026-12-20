# 0023 — Idea projects

Status: Accepted

## Context

Every project had to exist as a folder before worki could add it. To try an idea, the user had to
make a folder, run `git init` and commit something first. A browser or phone has no folder picker
at all ([0021](0021-websocket-api.md), [0022](0022-mobile-layout.md)).

## Decision

- **An idea is an ordinary git project** that worki creates from a name
  (`ProjectService::create_idea`, `worki-core/src/service/ideas.rs`): folder, `git::init`, then
  `add_project`. No new kind and no database column. Git, not a plain folder, because a folder
  can't become a git project in place ([0019](0019-plain-folder-projects.md)) and an idea that
  grows needs worktrees.
- **It lives in `~/worki/ideas/<slug>`**, next to `~/worki/worktrees`. The typed name stays the
  project's name. Local only, and the folder isn't configurable.
- **`git::init` makes an empty first commit** on `main`, since a worktree can't start from a branch
  without commits. It skips signing and hooks: nothing is in it, and a signing prompt would hang.
  Without a git identity, creating fails and says how to set one.
- **A failed creation deletes the folder it made**, never one that was there before.
- **Removing an idea can delete it** (`delete_idea`), off by default. Files go to the Trash
  (`worki_isolation::os::move_to_trash`), after the isolation cleanup. What can't be moved stays and
  is named in a warning.
- **What counts as an idea is decided from the path** (`idea_files`): a local project whose resolved
  folder sits directly in the ideas folder. Its worktrees go along only when they are under the
  project's worktree folder and git resolves them back to this repository, because projects with the
  same name share a worktree folder and an agent may be able to change git's list.
- **UI**: "New idea…" in the add menu, the welcome screen and the command palette. On a phone it
  sits above the project in New, which then continues with the idea as the project.

## Consequences

- User Isolation refuses the main checkout ([0003](0003-user-isolation.md)), so there an idea needs
  a worktree before an agent can start.
- A repository the user puts in `~/worki/ideas` and adds also counts as an idea.

## Don't break

- worki deletes a project's files only through `delete_idea`, and only when the user asks.
- The core checks that the project is an idea; the UI's check is not enough.
