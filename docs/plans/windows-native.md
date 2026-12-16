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

Built in Phase 0: see [0018](../adr/0018-platform-layer.md) for the modules, their items and the
OS facts. Windows adds a `windows.rs` to each, plus in `os`: Git Bash for `sh`/`user_shell`, a
junction for `link`, no-op `set_mode`, and `shell_path`/`native_path` (`C:\x` ↔ `/c/x`), which
container mounts use too (§5). The facts on Windows: `ENGINES_IN_VM` true (Docker Desktop,
`podman machine`), `AGENT_LOGIN_IN_FILE` true, `APPLE_CONTAINERS` false; `MacUser` becomes
unavailable through `Isolation::available()`. Phase 0b also takes the Unix-only list in 0018's
Consequences.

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
| Vault ([0005](../adr/0005-secrets.md)) | Keychain / Secret Service | Credential Manager (generic credentials `io.fibe.worki/0`, `/1`, …: one holds 2.5 KB) |
| Keep awake | `caffeinate` / `systemd-inhibit` | `SetThreadExecutionState(ES_CONTINUOUS \| ES_SYSTEM_REQUIRED)` on a held thread |
| "Open in" | `.app` / `.desktop` | Start-menu `.lnk` and `App Paths`; editors get the folder as an argument |
| Data dir, `HOME` | `$HOME` | `%USERPROFILE%`; Git Bash sees `HOME` as `/c/Users/<you>` (29 `HOME` uses to check) |
| UI (`platform.ts`) | "Mac"/"computer", "Keychain"/"keyring" | "PC", "Credential Manager"; title bar without traffic lights |
| Tauri config | `tauri.linux.conf.json` | `tauri.windows.conf.json`: no transparency, WebView2 bootstrapper |

### 3. Runtime primitives (Phase 2: spike first, redesign only what fails)

Each spike was an `#[ignore]` test in `worki-pty/tests/windows_spikes.rs` that ran Git Bash
under `portable-pty` (ConPTY), in a CI step on `windows-latest`. All four passed, and they were
removed; git history keeps them.

1. **Status markers** ([0009](../adr/0009-agent-status-in-band.md)): does `$(tty)` give a path
   a hook (a child of `claude.exe`) can open, and does an `OSC 777` written there reach worki's
   PTY reader? ConPTY re-renders output; unknown OSCs pass through only on recent Windows
   builds. Fallback: hooks write to `$WORKI_TTY` = a named pipe `\\.\pipe\worki-<session>`
   (`//./pipe/…` in Git Bash) that worki reads and feeds into the same `activity` scanner.
2. **MCP link** ([0017](../adr/0017-agents-delegate-through-worki-mcp.md)): does `mkfifo`
   work between two MSYS `sh` processes (`mcp_link_command` and `MCP_SERVER_COMMAND`)? Both
   ends are MSYS, so Cygwin FIFOs may work as they are. Answered by the real
   `mcp_link_joins_the_agent_to_worki_across_restarts`. Fallback: the same named pipe scheme.
3. **Delegate kill**: does the `trap`/`kill` wrapper (`delegate_request` in `launch.rs`) stop a native
   `claude.exe` child and its children? Fallback: worki kills the job object of the PTY.
4. **Codex notify, Claude statusLine**: both are `sh`; check they run when Codex/Claude start
   them from Windows (`sh` on `PATH` inside Git Bash).
5. **Resize and input**: ConPTY resize, Ctrl+C, bracketed paste in xterm.js.

First results (CI run 49525125107, Windows Server 2025, Git 2.56): the MCP link through FIFOs,
the delegate wrapper, `kill` of a native child and its children, Ctrl+C and resize all work with
no change. `$(tty)` gives `/dev/cons0`; whether a hook under a native agent can write there is
still open.

Full suite (CI runs 49587506439, 49615417880): all four spikes now pass, so status markers
reach the PTY through `$(tty)` and need no named pipe. Found and fixed:

- Git Bash is a Cygwin program and reads its Windows command line by Cygwin's rules: inside
  quotes `\\` becomes `\`, and outside them `"`, `'`, `*`, `{a,b}` and a leading `~` are
  special. `os::command` writes the command line of a Git Bash program itself, in Cygwin's
  quoting. portable-pty can't take a written command line, so `os::args_for` doubles the
  backslashes it would let Cygwin halve; an argument it passes unquoted (no space, tab, newline
  or `"`) still must not hold `'` or a glob character. worki's PTY launches pass none.
- ConPTY keeps a program's output open after it ends, so `run_interactive` (sign-ins) closes the
  terminal once the program exits instead of waiting for the end of its output.
- Codex quotes the notify payload by the native rules, which Git Bash misreads, so the notify
  script finds `thread-id` and its id without relying on quotes or backslashes.
- A plain folder's path came back from Git Bash as `/c/…` and is now stored in Windows
  spelling; the agy wrapper writes its `HOME` in Git Bash spelling.
- Killing a Git Bash program kills only the stub of its `exec`, not the program it became or its
  children. A stopped MCP server left its reader of the `down` FIFO behind, which took the next
  server's answers (the hung link test). The server now stops that reader when its stdin ends,
  and no longer depends on `exec`; FIFOs work as they are.

Open:

- Known limit: Codex passes a notify payload without spaces unquoted, and Git Bash drops it as a
  `{a,b}` pattern that names no file (`MSYS=noglob` would keep it but breaks `\"` escapes). That
  turn then records no conversation and gives no notification. Real payloads hold the agent's
  last message, which almost always has spaces. A full fix would relay the payload through a
  native program (PowerShell, in an environment variable), at about 0.3 s per turn.
- Hooks and the status line are run by the agents, which quote by the native rules: a script
  with `\\` not before a `"` would lose a backslash there too. The ones worki writes avoid that,
  except the tmux branch, which Windows doesn't take.

### 4. SSH projects ([0007](../adr/0007-remote-projects-over-ssh.md), Phase 3)

The remote side is unchanged. On the Windows side:

- Windows OpenSSH has no `ControlMaster`/`ControlPersist`: leave out the mux options there and
  accept one connection per command, or ship and use Git for Windows' `ssh.exe`, which has
  them. Prefer Git's ssh (same toolchain as git, mux works).
- The askpass helper (`ssh.rs`) is a shell script: run it through Git Bash, or write a `.cmd`.

Done: `os::tool("ssh")` is Git's `ssh.exe`, which runs the askpass script by its `#!` line;
the control socket and askpass paths are in Git Bash's spelling. Not yet run against a host.

### 5. Containers with path mapping (Phase 4)

Same-path mounts ([0004](../adr/0004-container-isolation.md)) can't hold: `C:\…` is not a Linux
path. Map instead, and keep everything else in 0004.

Done (code, not yet run against an engine on Windows): `C:\x` is `/c/x` inside, pinned git
pointers are rewritten copies, relative pointers were rejected and sbx is off on Windows. The
details and reasons are in [0004](../adr/0004-container-isolation.md).

Left:

- Run the `containers` tests with Docker Desktop and with Podman on a Windows machine. CI
  runners can't run Linux containers.
- **Ownership and speed**: files written in the container belong to the user on NTFS (Docker
  Desktop maps them). Bind mounts from NTFS into the WSL2 VM are slow; the doctor can say so,
  nothing more.

### 6. Release (Phase 5, [0016](../adr/0016-release-and-ci.md))

- `windows` job in `release.yml`: `pnpm tauri build --bundles nsis` on `windows-latest`,
  x86_64, signed update files, `windows-x86_64` in `latest.json`.
- Authenticode signing (certificate or Azure Trusted Signing); without it SmartScreen warns.
- Installer checks for Git for Windows and links to it; worki doesn't bundle it.

Done: the `windows` release job, `windows-x86_64` in `latest.json`, signing when the
`WINDOWS_CERTIFICATE` secret is set, the installer hook and the `.ico` in the bundle. Left: a certificate (or Azure Trusted Signing), and a tagged
pre-release installed and updated on a Windows machine.

## Phases and how each is verified

| Phase | Content | Verified by |
|---|---|---|
| 0 (done, [0018](../adr/0018-platform-layer.md)) | Platform layer on macOS and Linux only: one module pattern, `os`, `Isolation::available`, `platform.ts` table. No behaviour change | Existing tests and CI on macOS and Ubuntu |
| 0b (done) | `windows.rs` stubs, compile gates, Windows CI job (build only) | `cargo check --target x86_64-pc-windows-msvc` here, CI on `windows-latest` |
| 1 (done) | Bash locator, path conversion, vault, keep awake, openers, UI strings | Cross-clippy for `x86_64-pc-windows-gnu` (mingw) in a container, path tests on every OS. Not yet run on Windows |
| 2 (spikes pass) | Spikes for tty, FIFOs, kill; redesign of what fails | `worki-pty/tests/windows_spikes.rs` and the real MCP link and delegate tests through Git Bash, in CI steps that don't fail the job; redesign waits for their results |
| 3 (code done) | SSH projects | Manual, against a Linux host |
| 4 (code done) | Containers with path mapping, rewritten worktree pointers, sbx off | Unit tests on every OS (mapping tests on Windows); `containers` tests with Docker Desktop and Podman on a Windows machine still to run |
| 5 (code done) | Release job, signing, updater | A tagged pre-release installed on a Windows machine |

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
