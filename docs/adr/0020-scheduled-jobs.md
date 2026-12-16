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
  `enabled`, `next_run_at`, the job's own `worktree_path`) and table `job_runs` (status, message,
  session id, worktree, `seen`). Both cascade from their project. Runs are pruned to 200 per job
  and 90 days; active runs are kept.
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
- **Scheduler** (`crates/worki-app/src/jobs.rs`): a 10 s tick in the app process (ADR 0010, no daemon).
  `take_due_jobs` moves each due job's `next_run_at` on before it starts, so a job is never due
  twice. A run due more than 5 minutes ago (worki was closed) runs once if the job catches up,
  else is recorded as skipped. A job whose previous run is still active records a skipped run.
- **Settings before the first turn**: model, effort and permission mode go through the normal
  chat setting path. An ACP agent queues model and permission mode until its session exists and
  sends them ahead of the first prompt; it has no effort. A setting that fails is kept as the
  run's message.
- **Run status** comes from the run's session, each tick:
  - `waiting`: the session waits for the user (activity `Waiting`);
  - `running`: the chat works, which includes while its subagents and other background jobs run;
  - `done`: the chat is idle and finished at least one turn (`SessionInfo.turns_ended`), or it
    exited with code 0, or was closed;
  - `failed`: the launch failed, the agent exited with another code, or worki stopped before the
    run's session started;
  - `skipped`: see above.
  A run that ends is forgotten from the saved sessions, so worki doesn't reopen every old run at
  start; "Open session" resumes its chat by the session id instead. The next run of the job
  closes the last run's chat while it is idle, so one idle agent stays per job. A finished
  run's chat also closes once it has been idle for an hour, unless the user went on with it
  (it finished more turns since); this is kept in memory, which is enough because worki
  doesn't reopen those chats at start. Runs still active when worki starts lost their session
  at quit and are marked failed, keeping the session id.
- **Deleting conversations**: deleting a job closes every chat its runs started, working or
  not, and deletes what the agent saved for each. Removing a worktree does the same for every
  session worki knows there: open, reopened at start, or a job run's. worki deletes the agent's
  files itself, run where the agent ran and before the worktree's environment goes, because
  only Codex has a CLI to delete one session (`claude purge` takes a whole folder; Antigravity
  and Grok have none): Claude's `projects/*/<id>.jsonl` and `<id>/`, `file-history/<id>`,
  `session-env/<id>` and `todos/<id>-*`; Codex's rollout; Antigravity's `conversations/<id>.db`
  and `brain/<id>`; Grok's `sessions/*/<id>`. Search indexes beside them (Antigravity's
  summaries, Grok's FTS index) keep a title and preview. Copies on the providers' servers stay.
  Plain chats worki already forgot are not found. An idle close never deletes, since "Open
  session" needs the transcript.
- **UI**: a Jobs entry at the top of the sidebar opens the table of all jobs (latest 5 runs per job,
  plus older runs that still need the user); each project lists its jobs, and their runs'
  worktrees, in a "Jobs" section. Models and effort levels are free text with suggestions the
  agent offered in its last chat (`agentOptions` in the UI store: hints only, not backend state).

## Consequences

- Jobs run only while worki is open.
- Agents that can't chat (`canChat` false) can't run jobs.
- "Done" means the agent stopped and waits; worki can't tell a finished task from one it gave up.
- Fresh worktrees are not removed after a run; the user removes them like any worktree. The
  sidebar finds a job's worktrees by its runs and by the `job/<key>/` branch prefix.

## Don't break

- Runs start only through `start_chat` (and `Backend::launch`); no per-agent special case in the
  scheduler beyond the protocol's own settings.
- Move `next_run_at` on before starting a run.
- Never run a job in the main checkout under User Isolation.
- Only append migrations (ADR 0008).
