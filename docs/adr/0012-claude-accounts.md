# 0012 — Claude accounts

Status: Accepted. The Accounts UI rework (`ui/src/components/Accounts.tsx`) is **work in
progress**.

## Context

Users want a work and a personal Claude subscription at the same time, real subscription logins
(renewing, Remote Control), and no bleed of settings, memory or history between projects.

## Decision

- **Config is per project, login is per account.** `CLAUDE_CONFIG_DIR` is always the project's own
  folder (`projects/<slug>/claude`, or per worktree if chosen) — never shared across projects. Only
  the login is shared, via `CLAUDE_SECURESTORAGE_CONFIG_DIR` = the account's login folder, mounted
  into containers.
- **Every agent gets the same in containers** (`BUILT_IN_AGENTS`): Codex's folder via `CODEX_HOME`,
  agy's via `WORKI_AGY_DIR`, which `link_agent_dir_script` links to
  `~/.gemini/antigravity-cli` before each session (agy has no variable for it), and Grok's via
  `GROK_HOME`. All live at
  `projects/<slug>/<agent>` (or per worktree, following the same `claude_files` setting; always
  per worktree without an account). Their login file is a host symlink into the account's login
  folder (`agents::link_login`), and trust is written into the folder on the host.
- **Agents running as you never use a folder a container can write** (`paths::agent_dir`): without
  isolation the folder is `host/<agent>` next to the containers' `<agent>`. Agents run commands from
  their config (MCP servers, hooks, `notify`), so an agent in a container could otherwise have one
  run as you. The price is that history and settings aren't shared between the two. Folders from
  before the split stay with the containers and are not copied, as they can hold such commands.
- **worki never follows a link an agent left in these folders** (`agents/files.rs`). Agents can
  write them, so a link in place of `.claude.json`, `config.toml` or `identity.json` could make
  worki overwrite a file of the user's, or copy it to where the agent reads it. Such a link counts
  as a missing file and is replaced.
- **OpenCode has no accounts** (`sign_in: None`, `links_login: false`): its sign-in is an
  interactive provider picker worki can't drive. It uses the user's own login on the Mac and its
  folder inside an environment; in containers it signs in from provider keys in secrets.
- `AccountSignIn`:
  - `Folder` (default): shared login; `/login` and `/logout` disabled with
    `DISABLE_LOGIN_COMMAND`/`DISABLE_LOGOUT_COMMAND`, because switching in one session would switch
    every project on the account.
  - `Token`: `claude setup-token` → `CLAUDE_CODE_OAUTH_TOKEN`; no Remote Control.
  - `Session`: no account; each worktree signs in on its own.
- One account is the default; a project can pick another. Switching moves a worktree's environment
  the next time an agent starts there while none runs (`Outdated`).
- Sign-ins run in throwaway containers with throwaway config folders. The identity is verified and
  rejected if it belongs to another organization or an already-added account. Lines containing
  tokens are never logged.
- Off the Mac, sign-ins run on the host (`host_account_launch`) with the same folder variables:
  the agents keep their login in a file there anyway, so no container is needed. The agent must
  already be installed; worki never runs its installer in the user's own home.
- On the Mac without containers: the user's own Keychain login, or the account's token if picked.
  Codex and agy on the Mac use the project's account, when it picks one, the same way as in
  containers: `grant_access` gives them their own folder (`add_linked_agent_homes`), seeded once
  from the user's config, with the login linked in, and `NoIsolation` records it per worktree
  (`<data>/mac-agents`) and applies it to every launch there. Codex gets `CODEX_HOME` and keeps
  its login in the file (`cli_auth_credentials_store = "file"`). agy can't be told its folder:
  commands get a wrapper first on `PATH` that runs it with a `HOME` of its own linking to
  everything in the real one but `~/.gemini/antigravity-cli` (`mirror_home`); the shell itself
  keeps the real `HOME`, as tools replacing files there would otherwise stop writing the user's.
  A plain interactive shell doesn't get the wrapper. Grok gets `GROK_HOME` and always keeps its
  login in `auth.json`, which it writes through the link. agy otherwise moves a renewed login into the
  Keychain, which is the user's own, and empties the shared file, so wherever it has an account's
  login it runs with `AGY_CLI_FORCE_FILE_TOKEN_STORAGE` (`FileLogin::Env`): from the wrapper, and
  in containers from their creation.
  User Isolation always uses a token ([0003](0003-user-isolation.md)).
- The account a session is really signed in as is read with `claude auth status` where it runs.
- Project/worktree Claude folders are seeded once from the account/project (marked
  `.worki-started`).

- Everything worki knows per agent (folders, login, installer, trust file, token, skip-permissions
  flag, title) is one table, `worki_isolation::BUILT_IN_AGENTS`; core matches on its enums
  (`TrustFormat`, `LoginEmail`) and the UI loads it once through `built_in_agents`.

## Don't break

- Never give two projects the same `CLAUDE_CONFIG_DIR`.
- Keep `/login` disabled on shared logins.
- Never let an account sign in as someone else.
- The user's own `~/.claude` login stays untouched.
