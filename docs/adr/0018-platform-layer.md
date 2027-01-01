# 0018 — Platform layer

Status: Accepted

## Context

worki runs on macOS and Linux, and Windows is being ported
([docs/plans/windows-native.md](../plans/windows-native.md)). OS-specific code used to pick its
OS in several ways: `not(target_os = "macos")` meaning Linux, `cfg` blocks inside one file, a
`#[path]` swap. A third OS would break each `not(macos)`.

## Decision

- **One pattern.** An OS-specific concern is a folder: `mod.rs` holds the shared code and
  re-exports the interface by name; `macos.rs`, `linux.rs` and `windows.rs` give the same
  items with the same signatures. One block picks the file:

  ```rust
  #[cfg_attr(target_os = "macos", path = "macos.rs")]
  #[cfg_attr(target_os = "linux", path = "linux.rs")]
  #[cfg_attr(windows, path = "windows.rs")]
  mod platform;
  ```

  A file that lacks an item fails that OS's build; CI builds every OS, so the compiler checks the
  interface. No trait, no `dyn`.
- **Traits only for choices made at run time**: `Backend` ([0002](0002-pluggable-isolation-backends.md)),
  `Acl`. An OS is fixed at compile time and gets modules.
- **Every `cfg` names the OS it is for.** No `not(target_os = …)` or `!MACOS` stands for "the
  other one": a branch between OSes asks an `os` fact, also for a hint that exists on one
  OS only.
  Code that macOS and Linux share sits in `unix.rs` (selected with `unix`, or `pub use`d by
  `macos.rs` and `linux.rs`); a small difference inside it may use `cfg!(target_os = …)`.
- **Missing features are implemented as "unsupported"** (`dictation_unsupported.rs`,
  `mac_user/unavailable.rs` for User Isolation on Windows), so callers need no `cfg`.
- **The concerns**:
  - `worki-isolation::os`: `user_shell`, `sh`, `set_mode(path, Mode)`, `link`/`unlink`,
    `open_no_link`,
    `shell_path`/`native_path` (a path in Git Bash's spelling, `/c/x`, and back),
    `native_path_word` (the same inside a shell command), `log_dir`,
    `copy_to_clipboard`, `checks`
    (the doctor's checks of the host, such as a missing Git Bash), `move_to_trash`, and the
    facts callers branch on instead of the OS (`ENGINES_IN_VM`, `AGENT_LOGIN_IN_FILE`,
    `APPLE_CONTAINERS`, `CAN_COPY`, `DOCKER_SANDBOXES`,
    `DOCKER_SLOW_NETWORK_HINT`, `PROGRAM_DIRS`, `TAR_ARGS`, `USER_ISOLATION`, `INSTALL_PODMAN`). A new difference between OSes
    becomes a new fact, named for what it means.
  - `worki-isolation::vault`: `exists`, `key_names`, `read`, `write`, `check`; `file.rs` is the
    file store macOS debug builds and Linux without a Secret Service share ([0005](0005-secrets.md)).
  - `worki-isolation::acl`, `mac_user`: User Isolation ([0003](0003-user-isolation.md)). `acl`
    is `cfg(unix)`; `mac_user` is `unavailable.rs` on Windows.
  - `worki-core::openers` and `src-tauri::openers`: "Open in".
  - `worki-app::awake`: each OS file gives the `command()` that holds the computer awake;
    `unix.rs` runs it as a `Hold`, released on drop. `windows.rs` gives its own `hold()`, a
    thread that keeps `SetThreadExecutionState` until the `Hold` is dropped.
  - `worki-server::shutdown`: the signals that stop the server.
  - `src-tauri::platform`: the desktop window: `prepare_env`, `extend_menu`, `style_window`,
    `is_reopen` (a click on the Dock icon).
  - `src-tauri::dictation`: picked by path in `lib.rs`.
  - `src-tauri::tray`: `HIDE_ON_CLOSE`, whether closing the window keeps worki running in the
    tray. Off on Linux, where some desktops show no tray icon. `TEMPLATE_ICON`: macOS gets a
    black template glyph (`icons/tray-template.png`); the others the color app icon.
- **Isolation availability** is `Isolation::available()`; `validate` refuses what it rejects.
  `PLATFORMS[*].unavailableIsolations` in the UI says the same for the picker.
- **UI**: `ui/src/lib/platform.ts` has one entry per OS in `PLATFORMS`; components read
  `platform` (and `kbd`, `modKey`) and never test
  the OS themselves.

## Consequences

- Adding an OS means one `cfg_attr` line and one file per concern, plus one `PLATFORMS` entry.
- Every module has a `windows.rs`, so the workspace compiles for Windows, and the tests run
  there in CI. Shell code and Unix tools run through Git Bash (`os::sh`, `os::tool`). Still
  missing there: app icons, and the Win32 services (vault, keep awake, openers) have not run
  on a real machine. Still Unix-only: `acl`, `mac_user` (`unavailable.rs` stands in) and
  `vault/file.rs`.

## Don't break

- No `not(target_os = …)` for an OS, and no OS test in callers or components. That includes shell
  commands: an OS's own tool (`cygpath`, `pbcopy`) is named only in its OS file.
- Fixed shell paths and `std::os::unix` file calls go through `os`, or live in an OS file or a
  Unix-only module.
- `Isolation::available()` and the UI's `unavailableIsolations` agree.
- An item missing from an OS file fails that OS's build: a `mod.rs` re-exports its items by name,
  and a module picked by path in `lib.rs` or `main.rs` is called by name.
