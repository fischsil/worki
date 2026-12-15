<p align="center">
  <img src="src-tauri/icons/128x128@2x.png" width="128" height="128" alt="worki icon">
</p>

<h1 align="center">worki</h1>

<p align="center">
  <b>Run Claude Code, Codex, Antigravity and Grok in parallel, each in its own git worktree, each locked in its own sandbox. And let them hand each other tasks.</b>
</p>

<p align="center">
  <a href="https://github.com/fischsil/worki/releases/latest"><img src="https://img.shields.io/github/v/release/fischsil/worki?label=download" alt="Latest release"></a>
  <a href="https://github.com/fischsil/worki/actions/workflows/ci.yml"><img src="https://github.com/fischsil/worki/actions/workflows/ci.yml/badge.svg" alt="CI"></a>
  <img src="https://img.shields.io/badge/platform-macOS%20%7C%20Linux-lightgrey" alt="macOS and Linux">
  <a href="LICENSE"><img src="https://img.shields.io/badge/license-MIT-blue" alt="MIT license"></a>
</p>

<p align="center">
  <img src="docs/screenshots/hero.png" alt="A Claude Code chat in worki profiling slow tests, with a timing chart and three background jobs running" width="900">
</p>

On macOS, install with [Homebrew](https://brew.sh), or download the DMG from the
[latest release](https://github.com/fischsil/worki/releases/latest). On Linux, download the deb, rpm
or AppImage from the same release.

```bash
brew tap fischsil/tap
brew trust fischsil/tap
brew install --cask worki
```

Coding agents are at their best when you let them run on their own: accept edits, run the tests,
try again. That's exactly when you don't want them anywhere near your SSH keys, your browser
profile or your other repositories.

worki is a native app for macOS and Linux that gives every task its own git worktree, isolated
from the rest of your computer, and shows all your agents side by side: Claude Code, Codex, Antigravity, Grok or any
other command-line agent. Isolation isn't a plugin or a wrapper script; it's how worki starts every
agent.

## Claude Code, Codex, Antigravity and Grok, side by side

<p align="center">
  <img src="docs/screenshots/agents.png" alt="A Claude Code chat that handed a review to Codex and end-to-end tests to Antigravity, with Codex and Antigravity open in tabs next to it" width="900">
</p>

Use the agent that fits the task, or several at once. worki treats Claude Code, Codex,
Antigravity and Grok the same way: each runs in any isolation, as a chat or in its terminal, in tabs next
to each other, and signs in with [accounts of its own](#several-accounts-for-every-agent). worki
installs them where they run. Any other command-line agent, such as Aider, runs in a terminal.

### Agents that hand off to other agents

Tell Claude to "have Codex review this" or "ask Antigravity to write the tests", and it does:
Claude Code, Codex and Antigravity each get a `run_agent` tool through worki's own MCP server,
in chats and terminals alike; Grok gets it in chats. Any of the four can be the one handed the
task.

- **Any agent, any worktree.** The task runs in the caller's worktree, another worktree of the
  project, or another project's. The other agent works headless and hands back its final answer;
  the chat shows its icon while it works.
- **The target's isolation, not the caller's.** A delegate runs in the target worktree's
  isolation, with that project's variables and accounts. Isolated, it may do anything there;
  with no isolation ("This Mac, not isolated") it may only edit files.
- **You decide who gets in.** An agent may always hand tasks to its own project. Another project
  is open to it only if that project lets it in, under Project settings › General: no other
  project (the default), every project, or only the ones you tick.
- **Nothing runs on.** A delegate stops when you cancel it, when its caller's session ends, or
  after a time limit. Delegates can't delegate again.
- **Approval follows the caller.** An agent that asks before using tools asks before handing off,
  too.

## Isolation, built in

Pick where agents run, the **isolation**: a default under Settings › Isolation, and one per
project or worktree when they need another. worki sets it up, checks it and cleans it up again.

| Isolation | What the agent gets | Needs |
|---|---|---|
| **User Isolation** | A hidden user (`_worki`) that can only reach the worktrees it was given. Your home folder stays unreadable. On Linux, sessions also run in a bubblewrap sandbox. | A one-time admin setup; on Linux also `acl` and `bubblewrap` |
| **Docker (sbx)** | Its own Linux microVM per worktree | Docker's `sbx` |
| **Docker** | Its own container per worktree, from a small Alpine image worki builds for you | Docker Desktop |
| **Podman** | The same, on Podman | A Podman machine |
| **Apple containers** | Its own lightweight Linux VM per worktree, from the same image | Apple's [`container`](https://github.com/apple/container) on a Mac with Apple silicon and macOS 26 (macOS only) |
| **This Mac (or computer), not isolated** | Runs as you, for trusted work | — |

<p align="center">
  <img src="docs/screenshots/isolation.png" alt="A worktree's isolation, with passing checks and Save snapshot" width="900">
</p>

- **Only the worktree, nothing else.** The worktree is mounted (or, for User Isolation, granted
  by ACLs) at the same path as on your Mac, so paths in agent output match yours. Of the
  repository's `.git`, only what committing needs is writable; hooks and config stay read-only,
  so an agent can't plant anything that later runs as you.
- **No credentials unless you hand them over.** No SSH agent, no `~/.gitconfig` or git
  credential helper, no GitHub CLI login and none of your environment variables (API keys in your
  shell) reach an agent; it gets the terminal type, language and worki's own session variables,
  plus the tokens you store for an isolation. Without isolation, an agent runs as you.
- **A doctor for every backend.** Checks phrased the way you'd want to read them ("_worki can't
  read files in your home folder") with one-click fixes: create the agent user, start the
  sandbox daemon, Podman machine or Apple's container services, install the Linux kernel Apple
  containers boot, build the image.
- **Agents ready inside the sandbox.** Claude Code, Codex, Antigravity, Grok or any other agent is
  installed in a worktree's sandbox or container the first time you start it there, and the agent trusts
  the worktree without asking. Claude Code gets the settings you define for isolated sessions.
  Each agent signs in with one of your [accounts](#several-accounts-for-every-agent) (Claude Code
  with User Isolation: a token that uses your subscription), while your own logins stay
  untouched. Without an account, an agent signs in inside each sandbox or container by itself.
- **Variables, and secrets in your Keychain.** Set environment variables for every agent or for
  one project under Variables, the project's over the global ones. Mark a variable as secret and
  its value goes to your Keychain (on Linux, your keyring through the Secret Service) instead of
  worki's settings.
- **Snapshots.** Install what a project needs (a JDK, system packages) once, save the worktree's
  sandbox or container as a snapshot, and the project's new worktrees start from it with
  everything installed.
- **A shared project folder.** Turn it on, and every worktree's sandbox or container of the
  project gets the same folder at `/worki/project` (`$WORKI_PROJECT_DIR`), for a build cache,
  say.
- **CPUs and memory.** Set how many CPUs and how much memory each sandbox or container gets,
  globally or per project. Left empty, the engine decides; a worktree's sandbox or container picks up
  new values the next time an agent starts there while none is running.
- **Agents stay put.** Sandboxes and containers keep running when worki quits (or stop, if you prefer), and
  Claude Code sessions pick up their conversation when worki starts again.
- **No leftovers.** Sandboxes, containers and agent-user access are removed together with their worktree or project.

<p align="center">
  <img src="docs/screenshots/settings.png" alt="Isolation settings: Docker (sbx) starting from a snapshot, with passing checks" width="900">
</p>

## Several accounts, for every agent

Use your company's Claude, ChatGPT, Google or Grok subscription for work projects and your own for
side projects, at the same time, without signing out and in again. Claude Code, Codex,
Antigravity and Grok each get their own accounts.

<p align="center">
  <img src="docs/screenshots/accounts.png" alt="Claude Code's page under Settings › Agents: two accounts, one marked as default and shared by two projects" width="900">
</p>

- **Sign in once per account.** Add accounts under Settings › Agents and approve each one in your
  browser. worki keeps every login in its own folder, apart from your own logins.
- **One account per agent and project.** Mark one account of each agent as the default; any
  project can pick another, agent by agent. Hover a project in the sidebar to see which account
  each of its agents uses, or filter the sidebar down to one account's projects. Every Claude
  Code session shows the account it's actually signed in as.
- **Real subscription logins.** Not API keys: the login renews itself, and Remote Control works.
  Every project on the account shares it, so you sign in once per account. To switch who an
  account is, sign in again under Settings › Agents; `/login` is off inside those sessions,
  since it would switch every project.
- **Projects share a login, nothing else.** Each project (or each worktree, if you like) has its
  own folder for each agent: settings, `CLAUDE.md`, skills, history and memory. Projects on one
  account share only its login. Or a project signs in with the account's `claude setup-token`
  token instead; such tokens only run the model, so Remote Control doesn't work with them. Or it
  uses no account at all: each worktree's sessions sign in themselves with `/login`, and that
  login is shared with nothing, not even the project's other worktrees.
- **Switching is safe.** When a project changes account, each worktree's sandbox or container
  moves over the next time an agent starts there while none is running.

Accounts work in Docker (sbx), Docker, Podman and Apple containers. On the Mac itself (no
isolation), Codex, Antigravity and Grok use the account a project picks, with folders of the project's own,
and Claude Code can sign in with an account's token.

## Nothing happens out of sight

Creating a worktree, starting an agent in a sandbox, saving a snapshot: whatever worki does in
the background, you can watch it happen.

<p align="center">
  <img src="docs/screenshots/activity.png" alt="The Activity panel: an agent starting in Docker (sbx) with each step and the commands worki ran, a created worktree and a failed snapshot" width="900">
</p>

- **Every step, as it happens.** The sidebar shows what's running right now, and the worktree it
  runs for gets a spinner. The Activity panel keeps the recent operations with when they started
  and how long they took.
- **The commands it ran.** Each step lists the commands worki ran for it: `git`, `docker`, `sbx`,
  `ssh`, your setup script. Secret-looking values are hidden.
- **Nothing blocks you.** Dialogs close as soon as you confirm; the work carries on in the
  background, and a failure shows up in the panel with its error.
- **A log file.** worki writes what it does, warnings and errors to a daily log, kept for a
  week: `~/Library/Logs/io.fibe.worki` on macOS, `~/.local/share/io.fibe.worki/logs` on Linux.
  Help › Show Log Folder opens it. Command output stays out of it.

## Chat or terminal

<p align="center">
  <img src="docs/screenshots/chat.png" alt="Claude Code as a chat: a diagram, a chart and a permission request" width="900">
</p>

Run Claude Code, Codex, Antigravity or Grok in its terminal, or as a chat that worki draws itself. When
a worktree has no session yet, it lists your agents with a Start button each.

- **The conversation, readable.** Answers stream in as Markdown, tool calls fold into one line
  each and open to show the command, the diff or the output.
- **Questions as buttons.** Permission requests get Allow and Deny, the agent's questions their
  options, and Esc stops a turn.
- **Switch while you talk.** Model, effort and permission mode sit under the message box.
- **Attach text files and images, or paste screenshots.** worki reads them itself, so they reach agents in any
  isolation.
- **Visuals in place.** Diagrams (Mermaid), drawings (SVG) and charts (HTML, in a sandboxed frame)
  match worki's theme and open full-window. Diagrams and drawings zoom and save as SVG or PNG;
  charts save as HTML. Images that tools return show up in the conversation.
- **Run the snippets.** Copy any code block from an answer, or run a shell snippet in the
  worktree's isolation.
- **Picks up where you left off.** Chats reopen with their history when worki starts.
- **Continue on your phone.** Turn on Remote Control below the message box and carry on in the
  Claude app or on claude.ai/code; what you send from there shows up in worki. Under Settings ›
  Agents, new Claude Code sessions, terminals included, start with it. worki allows it in Docker
  (sbx) for you. Codex chats have it too: turn it on, pair the ChatGPT app with the code worki
  shows, and carry on there. Antigravity terminals start
  with it when you turn that on under Settings › Agents.

<p align="center">
  <img src="docs/screenshots/terminal.png" alt="Claude Code in its terminal, running the tests in Docker (sbx)" width="900">
</p>

<p align="center">
  <img src="docs/screenshots/start.png" alt="A new worktree with a Start button for Claude Code, Codex, Antigravity, Grok and a shell in Docker (sbx)" width="900">
</p>

Choose which one agents open as under Settings › Agents. A new worktree offers every agent and a
shell; the **+** menu lists the same, and ⌥-click opens the other.

**Codex**, **Antigravity** and **Grok** run as a chat or in a terminal, in any isolation. worki installs
them, signs them in with an account or a code you approve in the browser, and resumes their
conversations when worki starts again. Codex shows up under **Needs you** when it asks for
approval or finishes a turn. The status bar details (account, cost, context use) are Claude Code
only.

## From task to pull request

<p align="center">
  <img src="docs/screenshots/branch.png" alt="The Branch tab: status against origin/main, commits and the open pull request" width="900">
</p>

- **Commit** the files you pick from the **Changes** tab, or let the agent write the commit
  messages.
- **Branch** tab: how the branch stands against its target (what it was started from, or one you
  pick later), with **Rebase** (it fetches first; on conflicts nothing changes and the agent can
  resolve them), the branch's commits and every file it touched. A badge on the tab shows
  commits waiting to be pushed, and the panel always says where a push goes (`origin/<branch>`),
  in orange when it overwrites.
- **Pull requests** through the GitHub CLI: create one, follow its checks, push new commits, and
  pull review comments into worki to send them to the agent. The sidebar shows each worktree's
  pull request (open, draft, merged or closed) and marks failed checks.
- **Open pull requests in the sidebar.** Each project lists your pull requests and the ones you're
  asked to review. **Check out** one without a worktree and worki creates a new one for it, forks
  included.
- **Review in place.** Comment on any diff line, expand hidden context, and send the comments to
  the agent as one review.

Turn on the sidebar's pull request lists under Settings › General. The command that writes
commit messages and pull request descriptions is under Settings › Agents. Pull requests need
[`gh`](https://cli.github.com) installed and signed in (`gh auth login`).

## Everything around it

- **Parallel worktrees.** Branch off any existing branch in one step, with an optional setup
  script (`pnpm install`, copying `.env` files) that runs in the same isolation as the agent.
- **Your sidebar, your order.** Drag projects into the order you like, and hover one for its
  path and accounts.
- **See who needs you.** Agents waiting for an answer are listed under **Needs you**, across all
  projects, the moment they ask, with a notification and a Dock badge.
- **Real terminals.** Agent and shell sessions in GPU-rendered terminals that keep running when
  you switch worktrees, a Mac terminal of your own below the agent (⌃\`) that runs outside the
  worktree's isolation, and links that open in your browser, sign-in links included. For Claude
  Code, the status bar shows account, cost and context use, and everything else on click. YOLO mode is one checkbox per agent.
- **Remote projects.** Work on repositories on an SSH host, with saved hosts you set up once;
  terminal sessions run in tmux there and survive a dropped connection.
- **Keyboard first.** ⌘K jumps to any worktree or action (fetch, snapshots, settings pages, open in), ⌘T starts an agent, ⌘J shows the
  changes. On Linux, Ctrl takes the place of ⌘.
- **Open in anything.** Jump to the worktree in your editor or terminal from the toolbar.

## Getting started

1. Download `worki_<version>_aarch64.dmg` from the
   [latest release](https://github.com/fischsil/worki/releases/latest). It runs on Macs with
   Apple silicon and macOS 13 or later, and is signed and notarized by Apple.
2. Open the DMG and drag **worki** into **Applications**. Or install it with Homebrew:

   ```bash
   brew tap fischsil/tap
   brew trust fischsil/tap
   brew install --cask worki
   ```

3. For container isolation, install Docker's `sbx`, Docker Desktop, Podman or Apple's
   `container` (`brew install container`). User Isolation needs nothing extra.

On Linux, download the package for your machine (`amd64`/`x86_64` or `arm64`/`aarch64`) from the
[latest release](https://github.com/fischsil/worki/releases/latest):

```bash
sudo apt install ./worki_<version>_amd64.deb      # Debian, Ubuntu
sudo dnf install ./worki-<version>-1.x86_64.rpm   # Fedora, RHEL, openSUSE (zypper)
```

or make `worki_<version>_amd64.AppImage` executable and run it. All three update themselves. worki is
tested on Ubuntu 24.04. User Isolation there needs the `acl` and `bubblewrap` packages and a
polkit agent (any desktop session has one); its setup installs an AppArmor profile that lets
bubblewrap run where Ubuntu restricts user namespaces. Secrets go to your keyring (GNOME Keyring
or KWallet); without one, worki keeps them in a file only you can read, and the doctor says so.
Apple containers and dictation are macOS only.

Add a repository with **+**, create a worktree, pick its isolation, and start an agent. The
doctor walks you through anything that's missing.

### Build from source

You need Rust (stable), Node 20+ and pnpm, plus the Xcode command line tools on macOS. On
Ubuntu, install the libraries Tauri needs:

```bash
sudo apt install libwebkit2gtk-4.1-dev libgtk-3-dev libayatana-appindicator3-dev librsvg2-dev libssl-dev libdbus-1-dev pkg-config
```

```bash
git clone https://github.com/fischsil/worki.git
cd worki
./start_dev.sh
```

`start_dev.sh` installs the frontend dependencies when needed, compiles the app and starts it with
hot reload for the UI.

On macOS, dev builds keep their secrets in `~/Library/Application Support/worki/dev-secrets.json`, readable
only by you, instead of the Keychain: macOS would ask again for Keychain access after every rebuild.

### Share setup with your team

Commit a `.worki.toml` to share the setup script, and the base branch worki picks up when the
project is added:

```toml
[worktree]
base = "main"
setup = """
cp "$WORKI_ROOT_PATH/.env.local" .env.local
pnpm install
"""
```

A setup script set in the project settings overrides the file.

## Development

```bash
cargo test --workspace
pnpm typecheck
```

The README screenshots are the real UI rendered against demo data (`ui/demo.html`):

```bash
scripts/screenshots.sh
```

End-to-end tests against real container engines (need `sbx`, Docker Desktop, a Podman machine
or Apple's container services):

```bash
cargo test -p worki-isolation --test containers -- --ignored
```

| Path | What |
|---|---|
| `crates/worki-isolation` | Isolation backends: User Isolation (macOS and Linux), Docker (sbx), Docker, Podman, Apple containers, SSH |
| `crates/worki-core` | Projects, worktrees and git (local and over SSH), SQLite store, agent settings |
| `crates/worki-pty` | PTY sessions with replay buffer and agent activity tracking |
| `src-tauri` | Tauri app and IPC commands |
| `ui` | React + Tailwind frontend |

Architecture decisions are in [docs/adr](docs/adr/README.md); the original design draft is
[docs/design.md](docs/design.md).

## License

[MIT](LICENSE)
