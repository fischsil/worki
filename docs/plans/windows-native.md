# Plan: Windows, native with Git Bash

Status: **draft for review** · Nothing built or run on Windows yet. Every runtime claim below is
an assumption until a phase's spike or the `windows-latest` CI job proves it.

## Goal

worki on Windows 10/11 x86_64 with the same features as on Linux, without User Isolation
([0003](../adr/0003-user-isolation.md)): isolation None, Docker, Podman, sbx and SSH; terminals
and chats; status ("needs you"); worki's MCP server and delegates; secrets; "Open in"; keep
awake; signed updates.

Out of scope: User Isolation, Apple containers, dictation (all hidden, as on Linux), arm64
Windows (a later release target).

## Decision: Git Bash is the POSIX layer

worki's runtime is `sh` code: launches, hooks, status markers, MCP pipes, delegate wrappers, git
helpers (`Host::sh`). On Windows it runs in the Git Bash of Git for Windows, which worki already
needs for git and which Claude Code needs for its hooks and Bash tool.

- **Find bash next to git**: `<git.exe dir>/../bin/bash.exe`, else
  `%ProgramFiles%\Git\bin\bash.exe`. Never `bash` from `PATH`: `C:\Windows\System32\bash.exe`
  is the WSL launcher. The doctor reports a missing Git for Windows with a fix link.
- **One path conversion** next to `shell_quote`: `C:\x\y` → `/c/x/y` for every path written
  into shell code, and back (`cygpath -w` rules) for every path read from shell output
  (`host_which`, `git worktree list` stays native: Git for Windows prints `C:/x/y`).
- Git Bash replaces `$SHELL` and `/bin/sh` (`none.rs` `user_shell`, `Host::sh`, `/bin/sh` in
  tests). `-l -i` keeps the user's `.bashrc` / version managers.
- Agents themselves are native (`claude.exe`, `codex.exe`); they run as children of Git Bash.

## Decision: one platform layer, one pattern

Today each OS-specific part picks its code in its own way: `not(target_os = "macos")` meaning
Linux (`openers`, `acl`, `mac_user`), `cfg` blocks inside one file (`vault.rs`, `awake.rs`), a
`#[path]` swap (`dictation`). A third OS breaks every `not(macos)`. The port first moves all of
them to one pattern, on macOS and Linux too, and adds no feature while it does.

### The pattern

Every OS-specific concern is a folder with the same three files:

```text
awake/
  mod.rs       shared code + the interface (re-exports of `platform::*`)
  macos.rs     same items, same signatures
  linux.rs
  windows.rs
```

```rust
#[cfg_attr(target_os = "macos", path = "macos.rs")]
#[cfg_attr(target_os = "linux", path = "linux.rs")]
#[cfg_attr(windows, path = "windows.rs")]
mod platform;

pub use platform::{hold, Hold};
```

- **The compiler is the interface check**: `mod.rs` re-exports named items, so a file that lacks
  one fails that OS's build (and CI runs all three). No trait, no `dyn`, no per-OS `if`.
- **Traits only where the choice is made at run time**: `Backend` (isolation picked by the user)
  and `Acl` stay traits. An OS is known at compile time, so it gets modules, not traits.
- **No `not(...)` for an OS.** Every `cfg` names the OS it is for; the three `path` lines are
  the only place an OS is picked.
- **A missing feature is a function that says so**, in the same file layout: Windows'
  `dictation` returns "unsupported", like Linux today. Callers never `cfg`.
- Code that is the same on two OSes lives in `mod.rs` or in a `unix.rs` that `macos.rs` and
  `linux.rs` both `pub use`, not in a fourth `cfg` branch.

### The concerns

| Module | Interface (sketch) | macOS | Linux | Windows |
|---|---|---|---|---|
| `worki-isolation::os` | `posix_shell() -> PathBuf`, `shell_path(&Path) -> String`, `native_path(&str) -> PathBuf`, `make_private(&Path)`, `make_executable(&Path)`, `link_dir(target, link)` | zsh, identity paths, `chmod`, symlink | sh, identity, `chmod`, symlink | Git Bash, `C:\x` ↔ `/c/x`, no-op, no-op, junction |
| `worki-isolation::vault` | `exists`, `key_names`, `read`, `write`, `remove`, `check` | Keychain | Secret Service | Credential Manager |
| `worki-isolation::acl`, `mac_user` | unchanged | ACLs, `dscl` | `setfacl`, `useradd` | not built |
| `worki-core::openers` | `detect_installed`, `is_app`, `app_name`, `is_terminal`, `open` | `.app` | `.desktop` | `.lnk`, App Paths |
| `src-tauri::awake` | `hold() -> Hold` (released on drop) | `caffeinate` | `systemd-inhibit` | `SetThreadExecutionState` |
| `src-tauri::openers` | as above, Tauri side | | | |
| `src-tauri::dictation` | `start`, `stop`, `supported()` | Speech framework | unsupported | unsupported |

- `os` is the one new module and the only home of the shell and path rules. Everything else
  calls it: `none.rs` (`user_shell` → `os::posix_shell`), `Host::sh` (`/bin/sh`), `ssh.rs`
  askpass, `agents.rs` links, container mounts (`shell_path` is also the container path, see
  §5). It lives in `worki-isolation`, the lowest crate; `worki-core` already depends on it.
- **Isolation availability** is one predicate, `Isolation::available() -> bool`, built from
  `cfg!` in one place. `validate`, the doctor and the picker use it; Apple containers on Linux,
  User Isolation and Apple containers on Windows, and sbx without path mapping are all "not
  available" through it. `backend()` stays one `match` with no `cfg`.
- **UI**: `platform.ts` exports `os: "mac" | "linux" | "windows"` and one table of strings per
  OS (`HOST`, `VAULT`, `REVEAL_LABEL`, `AGENT_HOMES`). Components read the table, never
  `navigator.userAgent`, and never test for an OS themselves.
- Runtime primitives (status channel, MCP link) stay one `sh` implementation. Only if a
  Phase 2 spike fails do they get an `os` function (`os::session_pipe`), with the same shell
  code on every OS reading the path it returns.

## Work by area

### 1. Compile and CI (Phase 0)

- After Phase 0 the Unix-only calls sit behind `os` (`make_private`, `make_executable`,
  `link_dir`) and the per-OS files. Gate what is left, imports included (`clippy -D warnings` flags unused
  imports on the other OS): `worki-core` `agents.rs`, `git.rs`, `launch.rs`; `worki-isolation`
  `none.rs`, `ssh.rs`, `vault.rs`, `acl/mod.rs`, `mac_user/mod.rs`; `src-tauri/openers/macos.rs`.
- `mac_user` and `acl` compile out on Windows; `Isolation::MacUser` is refused there like Apple
  containers are on Linux.
- Symlinks (`agents.rs`, agent home folders): directory junctions on Windows, file copies where
  a junction can't stand in. Plain symlinks need Developer Mode.
- File modes (`0o600` vault file, `0o755` wrappers): no-ops on Windows; the profile folder's ACL
  already limits access to the user. Wrappers become `.sh` files run through bash.
- Tests that call `/bin/sh` run through the bash locator, or are `cfg(unix)`.
- CI: add `windows-latest` to the `ci.yml` matrix (Git for Windows is preinstalled there).
- Local check from macOS: `cargo check --workspace --target x86_64-pc-windows-msvc` catches cfg
  mistakes; crates with C build scripts (SQLite) may need `cargo-xwin`.

### 2. Platform services (Phase 1)

| Area | macOS / Linux today | Windows |
|---|---|---|
| Vault ([0005](../adr/0005-secrets.md)) | Keychain / Secret Service | Credential Manager (one generic credential `io.fibe.worki`; split when over the 2.5 KB blob limit) |
| Keep awake | `caffeinate` / `systemd-inhibit` | `SetThreadExecutionState(ES_CONTINUOUS \| ES_SYSTEM_REQUIRED)` on a held thread |
| "Open in" | `.app` / `.desktop` | Start-menu `.lnk` and `App Paths`; editors get the folder as an argument |
| Data dir, `HOME` | `$HOME` | `%USERPROFILE%`; Git Bash sees `HOME` as `/c/Users/<you>` (29 `HOME` uses to check) |
| UI (`platform.ts`) | "Mac"/"computer", "Keychain"/"keyring" | "PC", "Credential Manager"; title bar without traffic lights |
| Tauri config | `tauri.linux.conf.json` | `tauri.windows.conf.json`: no transparency, WebView2 bootstrapper |

### 3. Runtime primitives (Phase 2: spike first, redesign only what fails)

Each spike is an `#[ignore]` test in `worki-pty/tests/` that runs Git Bash under `portable-pty`
(ConPTY), plus a CI step on `windows-latest`.

1. **Status markers** ([0009](../adr/0009-agent-status-in-band.md)): does `$(tty)` give a path
   a hook (a child of `claude.exe`) can open, and does an `OSC 777` written there reach worki's
   PTY reader? ConPTY re-renders output; unknown OSCs pass through only on recent Windows
   builds. Fallback: hooks write to `$WORKI_TTY` = a named pipe `\\.\pipe\worki-<session>`
   (`//./pipe/…` in Git Bash) that worki reads and feeds into the same `activity` scanner.
2. **MCP link** ([0017](../adr/0017-agents-delegate-through-worki-mcp.md)): does `mkfifo`
   work between two MSYS `sh` processes (`mcp_link_command` and `MCP_SERVER_COMMAND`)? Both
   ends are MSYS, so Cygwin FIFOs may work as they are. Fallback: the same named pipe scheme.
3. **Delegate kill**: does the `trap`/`kill` wrapper (`delegate_request` in `launch.rs`) stop a native
   `claude.exe` child and its children? Fallback: worki kills the job object of the PTY.
4. **Codex notify, Claude statusLine**: both are `sh`; check they run when Codex/Claude start
   them from Windows (`sh` on `PATH` inside Git Bash).
5. **Resize and input**: ConPTY resize, Ctrl+C, bracketed paste in xterm.js.

### 4. SSH projects ([0007](../adr/0007-remote-projects-over-ssh.md), Phase 3)

The remote side is unchanged. On the Windows side:

- Windows OpenSSH has no `ControlMaster`/`ControlPersist`: leave out the mux options there and
  accept one connection per command, or ship and use Git for Windows' `ssh.exe`, which has
  them. Prefer Git's ssh (same toolchain as git, mux works).
- The askpass helper (`ssh.rs`) is a shell script: run it through Git Bash, or write a `.cmd`.

### 5. Containers with path mapping (Phase 4)

Same-path mounts ([0004](../adr/0004-container-isolation.md)) can't hold: `C:\…` is not a Linux
path. Map instead, and keep everything else in 0004.

- **Mapping**: host `C:\Users\you\repo` ↔ container `/c/Users/you/repo`, the Git Bash spelling,
  so paths in agent output read the same in a Git Bash terminal and in a container. One function
  pair (`to_container`, `to_host`) used by `Mount::volume_arg`, `exec -w`, env paths
  (`CLAUDE_CONFIG_DIR`, `CODEX_HOME`, login dirs) and `made_with` read-back.
- **Git pointers**: absolute pointers (`.git` file, `admin/gitdir`) hold `C:/…` and break
  inside. Use relative pointers: create worktrees with `git worktree add --relative-paths`
  (Git ≥ 2.48) and convert existing ones with `git worktree repair --relative-paths` before a
  container is made for them. `commondir` is already relative. Relative pointers resolve the
  same on both sides because the mapping keeps the folder tree. The pinned read-only mounts of
  those files stay as they are.
- **Engines**: Docker Desktop (WSL2) and Podman (`podman machine`) take `C:\…:/c/…` volume
  arguments. sbx only mounts at the host path, so sbx needs either its own path mapping or stays
  hidden on Windows until it has one: check with the installed CLI.
- **Ownership and speed**: files written in the container belong to the user on NTFS (Docker
  Desktop maps them). Bind mounts from NTFS into the WSL2 VM are slow; the doctor can say so,
  nothing more.
- **Don't break** gets one change: "Mount at the same path" becomes "mount at the same path, or
  at its mapped path on Windows; git pointers are relative there".

### 6. Release (Phase 5, [0016](../adr/0016-release-and-ci.md))

- `windows` job in `release.yml`: `pnpm tauri build --bundles nsis` on `windows-latest`,
  x86_64, signed update files, `windows-x86_64` in `latest.json`.
- Authenticode signing (certificate or Azure Trusted Signing); without it SmartScreen warns.
- Installer checks for Git for Windows and links to it; worki doesn't bundle it.

## Phases and how each is verified

| Phase | Content | Verified by |
|---|---|---|
| 0 (done, [0018](../adr/0018-platform-layer.md)) | Platform layer on macOS and Linux only: one module pattern, `os`, `Isolation::available`, `platform.ts` table. No behaviour change | Existing tests and CI on macOS and Ubuntu |
| 0b | `windows.rs` stubs, compile gates, Windows CI job | `cargo check --target x86_64-pc-windows-msvc` here, CI on `windows-latest` |
| 1 | Bash locator, path conversion, vault, keep awake, openers, UI strings | Unit tests on the Windows runner |
| 2 | Spikes for tty, FIFOs, kill; redesign of what fails | `#[ignore]` tests run on the Windows runner or a Windows machine |
| 3 | SSH projects | Manual, against a Linux host |
| 4 | Containers with path mapping, relative worktree pointers | `containers` tests with Docker Desktop on a Windows machine |
| 5 | Release job, signing, updater | A tagged pre-release installed on a Windows machine |

## When this lands

- New ADR "Platform layer" (the pattern and the concerns table), landed with Phase 0, so
  later OS code follows it. New ADR "Windows (native, Git Bash)" with the other decisions; 0004 and 0016 get "Changed"
  sections; README index and `CLAUDE.md` line 1 ("macOS and Linux") are updated.
- 0016 "Don't break" adds: code must compile and pass clippy on Windows; Unix-only APIs behind
  `cfg(unix)` with a Windows path.

## Open questions

- Is a Windows machine available for Phases 2–5, or is the CI runner the only one? ConPTY and
  Docker Desktop behaviour can't be fully tested on a hosted runner (no Docker Desktop there).
- Minimum Windows build: the OSC passthrough in ConPTY may set it (Windows 11 22H2?).
- Git ≥ 2.48 for `--relative-paths`: require it on Windows, or fall back to no containers on
  older Git.
