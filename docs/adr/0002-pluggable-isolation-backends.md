# 0002 — Pluggable isolation backends

Status: Accepted

## Context

Isolation is worki's core promise: an agent must not reach the user's home, keys or other repos.
Several mechanisms are useful (macOS user, containers, microVMs, remote host), and new ones keep
arriving. Callers (sessions, setup scripts, sign-ins, doctor UI) must not care which one runs.

## Decision

- `Isolation` (`worki-isolation/src/lib.rs`) is a serde enum tagged by `kind`, camelCase:
  `None` (alias `me`), `MacUser{user}` (alias `user`), `DockerSandbox{template?}`,
  `Docker{image}`, `Podman{image}`, `AppleContainer{image}`, `Ssh{host,user?,port?,keep_alive}`.
  Legacy aliases and dropped fields stay accepted on read.
- `ProjectIsolation` = the same plus `Inherit`, minus `Ssh`. SSH is never chosen; it follows from
  `project.remote` ([0007](0007-remote-projects-over-ssh.md)).
- Resolution: worktree choice → project choice → global default (`IsolationSettings.default`).
  Worktree choices live in the `worktreeIsolation` setting keyed by worktree path. Changing a
  worktree's isolation releases its old environment.
- `Backend` trait: required `isolation`, `launch(LaunchRequest) -> Launch`, `grant_access`,
  `doctor`, `which`, `home`; everything else (`prepare`, `provision`, `release`, `remove`,
  `forget_project`, `shutdown`, templates/snapshots, `build_image`, home-file access,
  `capabilities`, instance queries) has a default so a backend implements only what it has.
- `core/launch.rs` builds the shell code; a backend only wraps it into
  `Launch{program,args,env,clear_env,cwd}`.
- `grant_access` runs for every isolation but SSH, `None` included: what it's given (agent
  folders, logins) every later `launch` in the worktree gets, without callers passing it again.
- `None` runs commands in the user's login shell. A non-interactive one skips rc files, so its
  launches get the `PATH` of a login interactive shell: an app started from the Dock has only
  the system's, and agents installed in `~/.local/bin` would not be found.
- `Outdated` (Keep / Replace / Refuse) decides what happens when an environment no longer matches
  its settings: sessions refuse while another session runs in the worktree, otherwise replace.
- Doctor: `Check{id,label,ok,detail,fix?}` with separate pass/fail wording, written as the user
  would want to read it. `Fix` = Provision | Prepare | GrantAccess | BuildImage; the UI dispatches
  it to the matching backend method.
- `scope_key()` is one key per isolation kind (not per image); secrets are scoped by it
  ([0005](0005-secrets.md)).
- Predicates: `is_confined()` (all but None and Ssh), `is_container()` (the four engines).

## Consequences

- A new mechanism is one enum variant + one backend + a picker option.
- Inputs are validated in Rust before use: user names, image refs, env names (alphanumeric/`_`
  only, which blocks option smuggling like `A,LD_PRELOAD`).

## Don't break

- Sessions, chats, setup scripts and sign-ins all go through `Backend::launch`.
- Callers never `match` on a mechanism to do something the trait should do; add a trait method
  with a default instead.
- Keep serde backward compatibility of `Isolation`/`ProjectIsolation` (stored as JSON).
