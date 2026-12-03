# 0016 — Release, versioning and CI

Status: Accepted

## Decision

- **Version** lives in three files kept in sync: `Cargo.toml` (`workspace.package.version`),
  `package.json`, `src-tauri/tauri.conf.json` (+ `Cargo.lock`). A bump is its own
  "Release x.y.z" commit touching only those.
- **Release** (`.github/workflows/release.yml`) runs on a `v*` tag, which must equal the
  `tauri.conf.json` version. It builds a universal app + DMG, signs and notarizes, verifies
  (`codesign`, `stapler`, `spctl`), writes `latest.json` for the updater, creates the GitHub
  release, and updates the Homebrew cask (`scripts/homebrew_cask.sh`) when the tap token is set.
- Bundle id `io.fibe.worki`, macOS ≥ 13, hardened runtime.
- **CI** (`ci.yml`, macOS): `pnpm build` (tsc + vite), `cargo fmt --check`,
  `cargo clippy --workspace --all-targets -- -D warnings`, `cargo test --workspace`.
- Tests needing real engines or agent CLIs are `#[ignore]`
  (`cargo test -p worki-isolation --test containers -- --ignored`, `worki-pty/tests/*`).
- `pages.yml` publishes `site/` with the screenshots.
- Local dev: `./start_dev.sh` (`pnpm tauri dev`); debug builds keep secrets in a file, not the
  Keychain ([0005](0005-secrets.md)).

## Don't break

- Keep the three version fields equal to the tag.
- Code must pass fmt, clippy with `-D warnings`, tests and typecheck before it's considered done.
