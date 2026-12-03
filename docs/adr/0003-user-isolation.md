# 0003 — User Isolation (hidden macOS user + ACLs)

Status: Accepted

## Context

The lightest real boundary on macOS without extra software: run the agent as another Unix user
that can reach only what it is given. Needs admin once, and must not let anything the agent writes
later run as the human.

## Decision

- **Privileged setup** only for creating/removing users and the sudoers rule.
  `worki-isolation/src/worki-admin.sh` is written as a 0700 temp file and run via
  `osascript … with administrator privileges`. It is idempotent.
  - Hidden users with UID/GID in 450–499, `Password '*'` (no login), primary group
    `_worki_agents` — **not staff**, because staff can read home folders.
  - Sudoers: `<human> ALL=(%_worki_agents) NOPASSWD: ALL`, checked with `visudo -cf`. Privilege
    only flows downward; per-project users never need another sudoers edit.
  - Removal refuses users worki didn't create. macOS blocks deleting users from an app without
    Full Disk Access, so removal opens a `.command` script in Terminal and waits.
- **Launch** (`mac_user.rs`): `/usr/bin/sudo -n -u <user> -H --preserve-env=NAMES -- /bin/zsh -l
  [-i] -c <cmd>` with `clear_env=true` and a system PATH. `-n` fails fast instead of prompting.
  Secret values travel in sudo's environment, never argv (a test checks this).
- **File access via ACLs** (`acl.rs`, `MacUserBackend::grant_access`), no root needed:
  - full for agent and human: the worktree, its admin dir under `.git/worktrees/`, `.git/objects`,
    `.git/refs`, `.git/logs`; read-write `FETCH_HEAD`;
  - read-only: the rest of `.git`; deny-modify on pointer files;
  - the human gets full access too, so agent-created files stay deletable;
  - `acl::confine` builds traverse-only routes from the first ancestor others can't enter, denies
    siblings, and adds an inherit-only deny so new entries start denied. On world-open paths it
    only touches folders the user owns. Removal purges by exact ACE text.
- **Refuses the main checkout** (`linked_worktree`): ACLs can't layer read-only `.git/config` and
  hooks under a writable checkout the way mounts can.
- "Use my installation": `share_host_executable` grants read-only on the install dir and symlinks
  the binary into the agent's `~/.local/bin`.

## Consequences

- No Keychain for the agent user: Claude signs in with a `setup-token` token
  ([0012](0012-claude-accounts.md)).
- Repos under TCC-protected folders (`~/Documents`, `~/Desktop`, iCloud) are unreachable.
- Tools that rewrite files may drop inherited ACEs; the doctor re-checks and `GrantAccess` repairs.

## Don't break

- The agent's primary group is never staff.
- `.git/config`, `.git/hooks` and pointer files are never writable by the agent.
- Never run User Isolation in the main checkout.
- Secrets only via `--preserve-env`.
