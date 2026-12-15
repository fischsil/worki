# 0018 — Platform layer

Status: Accepted

## Context

worki runs on macOS and Linux, and Windows is planned
([docs/plans/windows-native.md](../plans/windows-native.md)). OS-specific code used to pick its
OS in several ways: `not(target_os = "macos")` meaning Linux, `cfg` blocks inside one file, a
`#[path]` swap. A third OS would break each `not(macos)`.

## Decision

- **One pattern.** An OS-specific concern is a folder: `mod.rs` holds the shared code and
  re-exports the interface by name; `macos.rs` and `linux.rs` (later `windows.rs`) give the same
  items with the same signatures. One block picks the file:

  ```rust
  #[cfg_attr(target_os = "macos", path = "macos.rs")]
  #[cfg_attr(target_os = "linux", path = "linux.rs")]
  mod platform;
  ```

  A file that lacks an item fails that OS's build; CI builds every OS, so the compiler checks the
  interface. No trait, no `dyn`.
- **Traits only for choices made at run time**: `Backend` ([0002](0002-pluggable-isolation-backends.md)),
  `Acl`. An OS is fixed at compile time and gets modules.
- **Every `cfg` names the OS it is for.** No `not(target_os = …)` stands for "the other one".
  Code that macOS and Linux share sits in `unix.rs` (selected with `unix`, or `pub use`d by
  `macos.rs` and `linux.rs`); a small difference inside it may use `cfg!(target_os = …)`.
- **Missing features are implemented as "unsupported"** (`dictation_unsupported.rs`), so callers
  need no `cfg`.
- **The concerns**:
  - `worki-isolation::os`: `user_shell`, `sh`, `set_mode(path, Mode)`, `link`. The only place for
    fixed shell paths and `std::os::unix` file calls outside OS files.
  - `worki-isolation::vault`: `exists`, `key_names`, `read`, `write`, `check`; `file.rs` is the
    file store macOS debug builds and Linux without a Secret Service share ([0005](0005-secrets.md)).
  - `worki-isolation::acl`, `mac_user`: User Isolation ([0003](0003-user-isolation.md)).
  - `worki-core::openers` and `src-tauri::openers`: "Open in".
  - `src-tauri::awake`: `hold() -> Hold`, released on drop.
  - `src-tauri::dictation`: picked by path in `lib.rs`.
- **Isolation availability** is `Isolation::available()`; `validate` refuses what it rejects.
- **UI**: `ui/src/lib/platform.ts` has one entry per OS in `PLATFORMS`; components read
  `platform` (and `HOST`, `VAULT`, `REVEAL_LABEL`, `AGENT_HOMES`, `kbd`, `modKey`) and never test
  the OS themselves.

## Consequences

- Adding an OS means one `cfg_attr` line and one file per concern, plus one `PLATFORMS` entry.
- Tests that run `/bin/sh` directly still assume a Unix host.

## Don't break

- No `not(target_os = …)` for an OS, and no OS test in callers or components.
- Fixed shell paths and `std::os::unix` file calls go through `os` or live in an OS file.
- A `platform` module re-exports its items by name, so a missing item fails the build.
