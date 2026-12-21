# 0016 — Release, versioning and CI

Status: Accepted

## Decision

- **Version** lives in three files kept in sync: `Cargo.toml` (`workspace.package.version`),
  `package.json`, `src-tauri/tauri.conf.json` (+ `Cargo.lock`). A bump is its own
  "Release x.y.z" commit touching only those.
- **Release** (`.github/workflows/release.yml`) runs on a `v*` tag, which must equal the
  `tauri.conf.json` version. The `macos` job builds the app + DMG for Apple silicon only (Intel
  Macs are not supported; a universal build doubled every download), signs, notarizes and verifies
  (`codesign`, `stapler`, `spctl`). The `linux` job builds a deb, an rpm and an AppImage on x86_64
  and arm64 runners, all with signed update files. The `windows` job builds an NSIS installer
  for x86_64, which is also its update file; it is Authenticode-signed when the
  `WINDOWS_CERTIFICATE` secret (a base64 `.pfx`) is set, else unsigned with a warning. The
  installer doesn't bundle Git for Windows: a hook (`src-tauri/windows/installer-hooks.nsh`)
  offers its download page when it finds no Git where the app looks for it. `publish` writes one `latest.json`
  (`darwin-*`, `linux-<arch>-{deb,rpm,appimage}`, `windows-x86_64`: the updater installs the
  package type it was installed from), creates the GitHub release, and updates the Homebrew cask
  (`scripts/homebrew_cask.sh`) when the tap token is set.
- Bundle id `io.fibe.worki`, macOS ≥ 13, hardened runtime.
- **CI** (`ci.yml`, macOS, Linux and Windows; Windows runs on pushes to `main` only, not on
  pull requests): `pnpm build` (tsc + vite), `cargo fmt --check`,
  `cargo clippy --workspace --all-targets -- -D warnings`, `cargo test --workspace`.
- **Rust version** is pinned in `rust-toolchain.toml`, so local, CI and release builds use the
  same compiler and clippy. CI and release install it with `rustup toolchain install`. Bump it in
  its own commit and fix new clippy warnings in the same commit.
- **Windows** runs every check in CI, and the shell code in tests runs through Git Bash
  (`os::sh`). Test failures there fail the job, as on the other OSes.
- **Linux** is released next to macOS. CI runs every check on macOS and Ubuntu (one matrix job);
  on pushes to `main` Ubuntu also bundles a deb, in its own target folder so the release build
  stays out of the test cache. `src-tauri/tauri.linux.conf.json` turns off the transparent window
  and, outside releases, updater artifacts (they need the signing key). Linux has its own
  implementation where macOS uses a system API: the Secret Service vault ([0005](0005-secrets.md)),
  desktop entries for "Open in" (`openers/linux.rs` in `worki-core` and `src-tauri`),
  `systemd-inhibit` for keeping awake, and User Isolation ([0003](0003-user-isolation.md)).
  Only dictation (`dictation_unsupported.rs`, mic hidden) and Apple containers (refused, hidden)
  are macOS-only, with vibrancy and the macOS app menu. The UI asks `ui/src/lib/platform.ts`
  whether it runs on a Mac, and takes "Mac"/"computer", "Keychain"/"keyring" from there.
- Tests needing real engines or agent CLIs are `#[ignore]`
  (`cargo test -p worki-isolation --test containers -- --ignored`, `worki-pty/tests/*`).
- `pages.yml` publishes `site/` with the screenshots.
- Local dev: `./start_dev.sh` (`pnpm tauri dev`); debug builds keep secrets in a file, not the
  Keychain ([0005](0005-secrets.md)).

## Don't break

- Keep the three version fields equal to the tag.
- Code must pass fmt, clippy with `-D warnings`, tests and typecheck before it's considered done.
- Code must also compile and pass clippy on Linux: OS-specific code follows the platform
  layer ([0018](0018-platform-layer.md)), with a file for each OS.
