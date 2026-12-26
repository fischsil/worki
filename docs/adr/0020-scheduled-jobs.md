# 0020 — Scheduled jobs

Status: Accepted

## Context

Users want to run a prompt again and again: update dependencies every weekday, fix flaky tests
every four hours, write a digest each morning. Agent providers have their own loops (Claude
`/loop`, cloud routines), but only for one agent, inside one conversation or outside worki's
worktrees, isolation and secrets.

## Decision

- **worki schedules, the agent only runs.** A job is a prompt, an agent profile (with optional
  model, effort and permission mode), a schedule and a place. A run is an ordinary chat session,
  started through `sessions::start_chat` and so through `Backend::launch` (ADR 0002); there is no
  second launch path.
- **Storage** (`worki-core/src/jobs.rs`, `store.rs`, migration 4): table `jobs` (spec as JSON,
  `enabled`, `next_run_at`, the job's own `worktree_path`) and table `job_runs` (status, message
  cut to 300 characters at a word, session id, worktree, `seen`). Both cascade from their
  project. Runs are pruned to 200 per job and 90 days; active runs are kept.
- **Schedule**: every N minutes (at least 1), or at `HH:MM` local time on chosen weekdays. A time
  a clock change skips runs an hour later. No cron.
- **Places**: a fresh worktree per run (branch `job/<key>/<MMDD-HHMMSS>` from the project's
  base or the job's), one worktree the job keeps (`job/<key>/worktree`), or the main checkout.
  `<key>` is the job's name as a slug, numbered to be unique in the project, and fixed when the
  job is created, so renaming a job keeps its worktrees. Jobs from before the key use their id's
  first 8 characters.
  A job can pick the isolation of the worktrees it creates (default: the project's); the main
  checkout, a folder and an existing kept worktree keep their own, which the job dialog shows
  with a link to change it. A folder
  project (ADR 0019) has only its folder, so a job there is a "global" job. The main checkout
  refuses User Isolation when the job is saved (ADR 0003), and a run is skipped while another
  session is open there.
- **Reusing the session**: a job can continue the last run's conversation (`reuse_session`)
  instead of starting a new one, only where runs share a place (the same worktree, the main
  checkout, a folder). A run closes the last run's chat and resumes it by its session id, so the
  run's status comes only from its own turns; while that chat works or waits, the run is skipped.
  A run starts a new conversation when the last one worked somewhere else. Runs that share a
  session list it once when their chats are deleted, and only the newest one follows the chat
  in the UI.
- **Scheduler** (`crates/worki-app/src/jobs/mod.rs`): a 10 s tick in the app process (ADR 0010, no daemon).
  `take_due_jobs` moves each due job's `next_run_at` on before it starts, so a job is never due
  twice. A run due more than 5 minutes ago (worki was closed) runs once if the job catches up,
  else is recorded as skipped. A job whose previous run is still active records a skipped run.
- **Settings before the first turn**: model, effort and permission mode go through the normal
  chat setting path. An ACP agent queues model and permission mode until its session exists and
  sends them ahead of the first prompt; it has no effort. A setting that fails is kept as the
  run's message.
- **The agent reports its result.** The prompt worki sends ends with `RESULT_INSTRUCTION`
  (`crates/worki-app/src/jobs/result.rs`): the final message ends with a line
  `Result: success — <summary>` or `Result: failure — <reason>`. A line, not an MCP tool, because
  it works for every chat agent and needs no approval that would hold an unattended run up.
  The chat layer knows nothing of it: `SessionInfo.outcome` (not sent to the UI) keeps how the
  last turn ended (`TurnEnded`'s `ok`, `interrupted`, `error`) and the main agent's last text in
  it, and the scheduler reads the line from that text. Only turns after a message sent in the
  session count, so a resumed conversation's history doesn't.
- **Run status** comes from the run's session, each tick (`crates/worki-app/src/jobs/status.rs`):
  - `waiting`: the session waits for the user (activity `Waiting`);
  - `running`: the chat works, which includes while its subagents and other background jobs run;
  - once the chat is idle after a turn, or exited with code 0: `failed` with the error when the
    last turn ended with one, `failed` with "Stopped" (not needing the user) when the user
    stopped it, else `failed` or `done` as the result line says, else `done` with "The agent
    didn't report a result";
  - `done` also when the session was closed;
  - `failed`: the launch failed, the agent exited with another code, or worki stopped before the
    run's session started;
  - `skipped`: see above.
  A failed run needs the user (the jobs' "Needs you") until they open or dismiss it.
- **Continuing a finished run.** The UI shows a finished run as `running` or `waiting` while the
  chat the user went on with works or waits (`liveRun`, applied in `useJobs`); the stored run
  stays finished, keeps its duration and doesn't hold the next run up. When such a chat finishes
  a turn, a new result line sets the run's status again, and an error does while the run had
  failed; a failure needs the user again. worki remembers in memory which turns of each chat it
  already took; a chat it reattached to replays them, and the same outcome again changes nothing.
  A run that ends is forgotten from the saved sessions, so worki doesn't reopen every old run at
  start; "Open session" resumes its chat by the session id instead. The next run of the job
  closes the last run's chat while it is idle, so one idle agent stays per job. A run that
  ends `done` closes its chat at once. A failed run's chat closes once it has been idle for an
  hour, unless the user went on with it (it finished more turns since); this is kept in memory,
  which is enough because worki doesn't reopen those chats at start. Runs still active when worki starts lost their session
  at quit and are marked failed, keeping the session id.
- **Deleting conversations**: deleting a job closes every chat its runs started, working or
  not, and deletes what the agent saved for each. Removing a worktree does the same for every
  session worki knows there: open, reopened at start, or a job run's. worki deletes the agent's
  files itself, run where the agent ran and before the worktree's environment goes, because
  only Codex has a CLI to delete one session (`claude purge` takes a whole folder; Antigravity
  and Grok have none): Claude's `projects/*/<id>.jsonl` and `<id>/`, `file-history/<id>`,
  `session-env/<id>` and `todos/<id>-*`; Codex's rollout; Antigravity's `conversations/<id>.db`
  and `brain/<id>`; Grok's `sessions/*/<id>`. OpenCode keeps its sessions in SQLite, so for it
  worki runs `opencode session delete`. Search indexes beside them (Antigravity's
  summaries, Grok's FTS index) keep a title and preview. Copies on the providers' servers stay.
  Plain chats worki already forgot are not found. An idle close never deletes, since "Open
  session" needs the transcript.
- **UI**: a Jobs entry at the top of the sidebar opens the table of all jobs (latest 5 runs per job,
  plus older runs that still need the user); each project lists its jobs, and their runs'
  worktrees, in a "Jobs" section. Models and effort levels are free text with suggestions the
  agent offered in its last chat (`agentOptions` in the UI store: hints only, not backend state).
  Before the first chat with an agent, `agent_options` starts it on this computer, reads what it
  offers over its chat protocol, stops it and deletes the conversation it opened.

## Consequences

- Jobs run only while worki is open.
- Agents that can't chat (`canChat` false) can't run jobs.
- "Done" and "failed" are what the agent says of its task; worki doesn't check it. An agent that
  forgets the result line ends as "done" with a message saying so.
- Fresh worktrees are not removed after a run; the user removes them like any worktree. The
  sidebar finds a job's worktrees by its runs and by the `job/<key>/` branch prefix.

## Don't break

- Runs start only through `start_chat` (and `Backend::launch`); no per-agent special case in the
  scheduler beyond the protocol's own settings.
- Move `next_run_at` on before starting a run.
- Never run a job in the main checkout under User Isolation.
- Only append migrations (ADR 0008).
