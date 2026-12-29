<p align="center">
  <img src="src-tauri/icons/128x128@2x.png" width="128" height="128" alt="worki icon">
</p>

<h1 align="center">worki</h1>

<p align="center">
  <b>Run Claude Code, Codex, Antigravity, Grok and OpenCode in parallel, each in its own git worktree, each locked in its own sandbox. And let them hand each other tasks.</b>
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

Coding agents work best when you let them run on their own. That's exactly when you don't want
them near your SSH keys, your browser profile or your other repositories. worki is a native app
for macOS and Linux that gives every task its own git worktree, isolated from the rest of your
computer, and shows all your agents side by side.

## Every agent, side by side

<p align="center">
  <img src="docs/screenshots/agents.png" alt="A Claude Code chat that handed a review to Codex and end-to-end tests to Antigravity, with Codex and Antigravity open in tabs next to it" width="900">
</p>

- **Claude Code, Codex, Antigravity, Grok and OpenCode** (version 2 or later) run in any
  isolation, as a chat or in their terminal. Any other command-line agent runs in a terminal.
- **Agents hand each other tasks.** Tell Claude to "have Codex review this", and it does, through
  a `run_agent` tool from worki's own MCP server. The task runs in the target worktree's
  isolation, and another project lets agents in only if you allow it.

## Isolation, built in

| Isolation | What the agent gets |
|---|---|
| **User Isolation** | A hidden user that can only reach its worktrees; on Linux also a bubblewrap sandbox |
| **Docker (sbx)** | Its own Linux microVM per worktree |
| **Docker** / **Podman** | Its own container per worktree, from a small image worki builds |
| **Apple containers** | Its own lightweight Linux VM per worktree (macOS 26, Apple silicon) |
| **Not isolated** | Runs as you, for trusted work |

<p align="center">
  <img src="docs/screenshots/isolation.png" alt="A worktree's isolation, with passing checks and Save snapshot" width="900">
</p>

- **Only the worktree.** It appears at the same path as on your computer. Git hooks and config
  stay read-only, and no SSH agent, git credentials or shell variables reach the agent.
- **Set up for you.** A doctor checks every backend and fixes what it can in one click. Agents are
  installed where they run and trust the worktree.
- **Secrets in your Keychain** (your keyring on Linux), passed in as variables.
- **Snapshots, CPUs and memory.** Save a set-up sandbox for the project's new worktrees, and
  limit what each one gets.
- **No leftovers.** Environments go away with their worktree.

## On your phone

<p align="center">
  <img src="docs/screenshots/phone-main.png" alt="The phone inbox: one agent that needs permission, a workflow waiting for an OK, and two agents running" width="260">
  <img src="docs/screenshots/phone-chat.png" alt="A Claude Code chat on a phone, with a chart and a permission request" width="260">
  <img src="docs/screenshots/phone-jobs.png" alt="The Jobs page on a phone, one card per job" width="260">
</p>

Turn on **Settings › General › Browser access**, and worki serves the same app to a browser. On a
phone it switches to a layout of its own:

- **An inbox** of the agents that need you, the ones still running and the ones ready to review.
- **Answer from the inbox.** Allow a safe request with one tap. A risky command opens in full, and
  Allow needs a hold.
- **Follow any agent** in its chat, or watch its terminal.
- **Install it** on your home screen, and it opens like an app.

**Connect over Tailscale.** Turn on **Allow remote connections** in the tray menu, then choose
**Copy Link**: it copies the link with your computer's Tailscale name. The traffic stays encrypted in your
tailnet. To install worki as an app, the page needs HTTPS: `tailscale serve --bg 7340` gives it a
`https://<computer>.<tailnet>.ts.net` address, and then remote connections can stay off.

## Workflows, experts and jobs

<p align="center">
  <img src="docs/screenshots/workflows.png" alt="A workflow with six steps and four agents: Claude plans, Antigravity reviews the plan, Claude implements it, Codex reviews the code while Grok writes tests, then your OK and a pull request. Both reviews send the work back when they fail" width="900">
</p>

- **Experts.** An expert is one skill with its own agent, model and effort, such as
  a reviewer on Opus. Any agent can ask an expert for help.
- **Workflows.** Let the agents check each other. Here Claude plans a ticket and Antigravity
  reviews the plan; Claude implements it, then Codex reviews the code while Grok adds the tests.
  A failed review sends the work back. After your OK, Claude opens the pull request.
- **Your steps, your rules.** Chain experts and prompts, run some in parallel, wait for your OK,
  and on a failure stop, continue or go back. Each step gets the results of all steps before it.
  Draw it, write it in YAML, or let an agent write it. Start one from any chat with
  `/workflow:<id>`.
- **Scheduled jobs.** Run a prompt or a workflow on a schedule, in one or more projects: update
  the dependencies every weekday, fix flaky tests every four hours. Jobs run while worki is open.

A run that waits for you or fails shows under **Needs you**, on your computer and on your phone.

## Several accounts per agent

<p align="center">
  <img src="docs/screenshots/accounts.png" alt="Claude Code's page under Settings › Agents: two accounts, one marked as default and shared by two projects" width="900">
</p>

Use your company's subscription for work projects and your own for side projects, at the same
time. Each agent gets its own accounts: real subscription logins that renew themselves, one
default per agent, and any project can pick another. Projects share a login, nothing else.
OpenCode has no accounts: on your computer it uses the providers you signed in to, and in a
sandbox your providers' API keys from secrets.

## Chat or terminal

<p align="center">
  <img src="docs/screenshots/chat.png" alt="Claude Code as a chat: a diagram, a chart and a permission request" width="900">
</p>

- **A readable conversation.** Markdown answers, tool calls folded to one line, permission
  requests and questions as buttons, diagrams and charts in place.
- **Switch while you talk.** Model, effort and permission mode sit under the message box.
- **Attach files and images**, or paste screenshots; they reach agents in any isolation.
- **Continue on your phone** with Remote Control for Claude Code and Codex.
- **Or use the terminal.** Real, GPU-rendered terminals that keep running while you switch.

## From task to pull request

<p align="center">
  <img src="docs/screenshots/branch.png" alt="The Branch tab: status against origin/main, commits and the open pull request" width="900">
</p>

- **Commit** the files you pick, or let the agent write the message.
- **Rebase** safely against the branch's target, and see where a push goes.
- **Pull requests** through the GitHub CLI: open one, follow its checks, and send review comments
  to the agent. Check out anyone's pull request into its own worktree.

## Everything around it

- **See who needs you.** Waiting agents show under **Needs you**, with a notification.
- **Remote projects** on an SSH host, with sessions in tmux that survive a dropped connection.
- **Keyboard first.** ⌘K jumps anywhere, ⌘T starts an agent, ⌘J shows the changes.
- **Agents stay put** when worki quits, and pick up their conversations when it starts.

## Getting started

**macOS:** install with Homebrew (above) or the DMG from the
[latest release](https://github.com/fischsil/worki/releases/latest). It runs on Apple silicon with
macOS 13 or later, signed and notarized.

**Linux:** download the deb, rpm or AppImage (x86_64 or arm64) from the same release. worki is
tested on Ubuntu 24.04; User Isolation there needs the `acl` and `bubblewrap` packages.

For container isolation, install Docker's `sbx`, Docker Desktop, Podman or Apple's `container`.
Then add a repository with **+**, create a worktree and start an agent. The doctor walks you
through anything missing.

To share a setup script and base branch with your team, commit a `.worki.toml`:

```toml
[worktree]
base = "main"
setup = "pnpm install"
```

## Development

You need rustup, Node 24 and pnpm, plus the Xcode command line tools on macOS or the WebKitGTK
development packages on Linux.

```bash
./start_dev.sh            # build and start with hot reload
pnpm check                # fmt, typecheck, lint, clippy and tests, as CI runs them
scripts/screenshots.sh    # README screenshots from demo data
```

Read [CONTRIBUTING.md](CONTRIBUTING.md) before you send a pull request. Architecture decisions are
in [docs/adr](docs/adr/README.md).

## License

[MIT](LICENSE)
