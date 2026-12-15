# 0005 — Secrets

Status: Accepted

## Context

Agents need tokens (Claude, GitHub, API keys) but must not see the user's environment, and secrets
must not leak through `ps`, logs or disk.

## Decision

- **Storage**: one login-Keychain item, service `ch.worki`, account `vault`, holding a JSON map
  (`worki-isolation/src/vault.rs`). Key names live in the item's comment attribute so status checks
  never prompt; the data is read at most once per process and cached.
- **Debug builds on macOS** use `<data_dir>/dev-secrets.json` (0600, atomic write): the Keychain
  would prompt again after every unsigned rebuild.
- **Linux** keeps the same JSON map in one Secret Service item (attribute `application` =
  `io.fibe.worki`, label `worki`), over D-Bus with an encrypted session; GNOME Keyring, KWallet
  and KeePassXC provide it. Unlike the Keychain it has no per-app prompt: any of your processes
  can read it while it is unlocked, so key names need no separate attribute. When no Secret
  Service answers, worki falls back to that file, as `gh` does, and the doctor shows
  a "vault" warning; the next write while one answers moves the secrets into it and deletes the
  file.
- **Windows** keeps the JSON map in generic credentials of Credential Manager. One holds at most
  2560 bytes, so the map is split over `io.fibe.worki/0`, `/1`, …; a write deletes parts left
  over from a longer map. Like Secret Service it has no per-app prompt.
- **Keys**: `env:<scope>:<name>`. Scopes: isolation `scope_key`, `global`, `project:<id>`,
  `account:<id>`. Layering for a launch: isolation scope → global → project, later wins
  (`worki-core/src/secrets.rs`, `ProjectService`). Only value fingerprints are kept outside the
  vault. SSH passwords live in the vault too.
- **Plain variables**: values that aren't secret are kept in `AgentSettings.variables` (SQLite
  settings, scope → name → value, `global` and `project:<id>` only). A name is either a variable or
  a secret in a scope; setting one removes the other. Within a scope variables go in first, then
  secrets; scopes still layer as above.
- **Delivery**: secrets and variables go into `LaunchRequest.env`; the backend passes names, not values:
  sudo `--preserve-env=NAMES`, `<engine> exec -e KEY`, SSH writes an env file over stdin
  (umask 077) that the remote script sources and deletes.
- The agent gets none of the user's environment: no SSH agent, `~/.gitconfig`, credential helper,
  `gh` login or shell env vars — only TERM, LANG, `WORKI_*` and the secrets set for it.

## Don't break

- Secret values never appear in argv or traced command lines ([0014](0014-activities-and-tracing.md)).
- Status checks use `vault::has` / `is_set`, never read the data.
- No plaintext secrets on disk in release builds, except the Linux fallback file, which only
  exists while no Secret Service answers and always shows in the doctor.
