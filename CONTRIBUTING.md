# Contributing to worki

Thanks for helping. This page tells you how to set up, what a change must pass and how to send it.

## Before you start

- For a bug, open an issue with the bug form, or send a fix directly if it is small.
- For a feature or a change in behaviour, open an issue first, so we can agree on the approach.
- Read [docs/adr](docs/adr/README.md). The ADRs are the rules the code keeps. Open the ones your
  change touches; each has a **Don't break** list.

## Set up

You need:

- [rustup](https://rustup.rs). It installs the Rust version pinned in `rust-toolchain.toml`.
- Node 24 with pnpm (`corepack enable`).
- macOS: the Xcode command line tools.
- Linux: the WebKitGTK development packages. On Ubuntu 24.04:

  ```bash
  sudo apt-get install -y libwebkit2gtk-4.1-dev libgtk-3-dev libayatana-appindicator3-dev librsvg2-dev libssl-dev libdbus-1-dev pkg-config
  ```

Then:

```bash
./start_dev.sh
```

This installs the packages, builds worki and starts it with hot reload for the UI. Debug builds
keep secrets in a file, not in the Keychain ([ADR 0005](docs/adr/0005-secrets.md)).

## Checks

```bash
pnpm check
```

This runs `cargo fmt --check`, `pnpm typecheck`, `pnpm lint`, clippy with `-D warnings` and
`cargo test --workspace`. CI runs the same checks on macOS and Linux. A pull request must pass them.

- A source file has at most 500 lines of code, tests excluded. Split a file instead of raising the
  limit.
- Code must compile on macOS and Linux. Put OS-specific code in a per-OS `platform` file
  ([ADR 0018](docs/adr/0018-platform-layer.md)).
- Tests that need a real container engine or agent CLI are `#[ignore]`. Run them when you change
  that area: `cargo test -p worki-isolation --test containers -- --ignored`.

## Making a change

- Keep a pull request to one change. Split refactors from behaviour changes.
- Add or update tests for the behaviour you change.
- A new backend command uses `#[worki_macros::command]`, goes in `commands![…]`, is called only from
  `ui/src/lib/api.ts` and needs a demo mock ([ADR 0015](docs/adr/0015-frontend-ipc-and-state.md)).
- SQLite migrations are append-only ([ADR 0008](docs/adr/0008-persistence.md)).
- If your change alters a decision, update its ADR in the same pull request.
- For UI changes, add a screenshot to the pull request.

## Commit messages

Write the subject as a short imperative sentence that says what changes for the user, with no
prefix: "Keep job run messages to 300 characters", not "fix(jobs): truncate". Explain the why in
the body when it is not obvious.

## Using coding agents

You can write your change with a coding agent. [AGENTS.md](AGENTS.md) has the rules for agents
(`CLAUDE.md` imports it). You are responsible for the result: read the diff, run the checks and
be ready to explain every line.

## Releases

The maintainer makes releases. Don't change the version fields in a pull request
([ADR 0016](docs/adr/0016-release-and-ci.md)).

## License

By contributing, you agree that your contributions are licensed under the [MIT license](LICENSE).
