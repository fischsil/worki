# 0003 — User Isolation (agent user + ACLs; bubblewrap on Linux)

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
  - deny-modify on `config.worktree` in the admin dir and on the worktree's protected paths
    (see [0004](0004-container-isolation.md)). An owner can remove the entries on a file, so
    protected files the agent owns are first replaced with a copy of the human's;
  - the human gets full access too, so agent-created files stay deletable;
  - `acl::confine` builds traverse-only routes from the first ancestor others can't enter, denies
    siblings, and adds an inherit-only deny so new entries start denied. On world-open paths it
    only touches folders the user owns. Removal purges by exact ACE text.
- **Refuses the main checkout** (`linked_worktree`): ACLs can't layer read-only `.git/config` and
  hooks under a writable checkout the way mounts can. A plain-folder project has no `.git`, so the
  agent gets the whole folder (`grant_folder`) and Linux binds it back in
  ([0019](0019-plain-folder-projects.md)).
- "Use my installation": `share_host_executable` grants read-only on the install dir and symlinks
  the binary into the agent's `~/.local/bin`. A binary that is a real file in your `~/.local/bin`
  or `~/bin` (`agy`) is shared alone, since the files next to it are unrelated; if an update
  replaces it, it may need sharing again.

## Linux

The same backend (`MacUser`, `Isolation::MacUser`, serde tag `macUser`) runs on Linux. ACLs go
through one interface, `acl::Acl`, implemented with `chmod +a` (`acl/macos.rs`) and with
`setfacl` (`acl/linux.rs`); the rest of the platform differences live in `mac_user/macos.rs` and
`mac_user/linux.rs`, so `MacUser` itself has no `cfg`.

- **Setup**: `worki-admin-linux.sh`, run with `pkexec`. A system user in `_worki_agents`, home
  `/var/lib/worki-agents/<user>` (0700), shell `/bin/bash`, GECOS `worki agent`; the same sudoers
  rule. Removal (`userdel --remove`) needs no Terminal. The profile hook goes into `.profile`.
- **Why a sandbox**: on Linux, write access to a folder lets a user delete or rename any file in
  it, whatever that file's ACL says. The agent must write the worktree and its admin folder, so
  ACLs alone can't protect the pointer files. Reproduced: an agent rewriting
  `.git/worktrees/<name>/commondir` made the human's plain `git status` run its `core.fsmonitor`.
  The sticky bit (breaks git's lock-and-rename of `index`/`HEAD`) and `chattr +i` (root per
  worktree) don't fit.
- **Launch**: `sudo … -- /usr/bin/bwrap --dev-bind / / --tmpfs $HOME --bind <.git> --bind <wt>
  --ro-bind <pointer files and .git/config> [--ro-bind-try <shared installs>] --chdir <cwd> --
  /bin/bash -l…` (`mac_user/linux.rs`). Read-only bind mounts can't be written, renamed or deleted.
  The tmpfs hides your home except what is bound back in, which replaces the macOS sibling-deny
  entries (POSIX ACLs have no deny entries and no inherit-only defaults). Shared installs are
  recorded in `<data>/user-isolation/<user>.shared`, protected paths in `<user>.protected`. `continue_command` is built from `Backend::launch`, so it uses the same sandbox.
- **ACLs** (`setfacl -P`, never following symlinks): `u:agent:--x` on every folder of yours on the
  way to the targets (a named entry wins over "other", so they can't be listed); `rX`/`rwX` plus
  default entries on granted trees; no default entries on route folders.
- Needs `sudo`, `setfacl` (acl package), `bwrap` with unprivileged user namespaces, and a polkit
  agent in worki's login session for `pkexec`; the doctor checks `setfacl` and `bwrap`. Repositories outside your home are protected only by their own modes.
- **AppArmor**: Ubuntu 24.04+ (`kernel.apparmor_restrict_unprivileged_userns=1`) denies user
  namespaces to programs without a profile that allows them. Setup installs
  `/etc/apparmor.d/worki-bwrap` (`userns` for `/usr/bin/bwrap`), unless another profile already
  covers bwrap; it applies to every user's bwrap, as AppArmor can't scope by user. Removing the
  last agent user removes it.
- The doctor checks what the agent can see inside the sandbox, as sessions run: outside it the
  agent can read your other-readable dotfiles by name through its `--x` route entry. Commit
  access is checked on the real files, since the sandbox binds `.git` from them.
- The ACL mask clamps named entries: a file created with mode 0600 is unreadable for the other
  side until `GrantAccess` runs again.

## Consequences

- No Keychain for the agent user: Claude signs in with a `setup-token` token
  ([0012](0012-claude-accounts.md)).
- Repos under TCC-protected folders (`~/Documents`, `~/Desktop`, iCloud) are unreachable.
- Tools that rewrite files may drop inherited ACEs; the doctor re-checks and `GrantAccess` repairs.

## Don't break

- The agent's primary group is never staff.
- `.git/config`, `config.worktree`, `.git/hooks`, pointer files and protected paths are never
  writable by the agent.
- Never run User Isolation in the main checkout of a git project (plain folders: ADR 0019).
- Secrets only via `--preserve-env`.
