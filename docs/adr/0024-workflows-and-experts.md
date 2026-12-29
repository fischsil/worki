# 0024 — Workflows and experts

Status: Proposed (**work in progress**). Nothing is built yet. Amends
[0020](0020-scheduled-jobs.md) when accepted; 0020 stays as it is until then.

## Context

A job (ADR 0020) runs one prompt with one agent. Real tasks are chains: plan, implement, review,
go back on a failed review, wait for the user, merge. Users also want the same reviewer or
planner in every project, with its own agent, model and effort, and one job for several
projects. A prototype of the UI is the artifact "worki jobs and workflows prototype".

## Decision

### Experts

- **An expert is one skill with its own agent settings**: `~/.worki/experts/<id>/SKILL.md`.
  The frontmatter has `name`, `description`, `agent` (an agent profile id), `model`, `effort`
  and `version`. All of them are required; the body is the
  instructions.
- **Ids, not names.** An expert's id is its folder name, and a workflow's id is its file name.
  worki makes the id from the first name (a slug, numbered to be unique) and never changes it,
  like a job's key (ADR 0020). `name:` is only what the UI shows, so renaming changes no file
  name and no reference. Workflow steps name experts by id, and jobs name workflows by id.
- **Experts have no scope.** Every expert is available in every project, job and workflow.
- **worki sends the skill itself.** When a step runs an expert, worki reads the SKILL.md on the
  host and sends its body, the step input and the earlier steps' results as the first message
  through `start_chat`. Nothing is written into the user's or the project's `.claude/skills`
  (ADR 0009), nothing goes in argv (ADR 0005), and an isolated agent does not need to read
  `~/.worki` (ADR 0003, 0004). This works for every chat agent; agents with `canChat` false
  can't be experts.
- **Settings** go through the normal chat-setting path, as for jobs (ADR 0020): model and effort.
  The step runs with the permissions configured for its agent profile in the global settings, as any
  chat does.
- **Any agent can call an expert** through `run_expert(expert, task)` on worki's MCP server
  (ADR 0017); `list_experts` names them and `ORCHESTRATOR_PROMPT` mentions both. The expert runs
  as a step does (`workflows/run.rs` `start_task`): a new chat in the caller's worktree with the
  expert's agent, model and effort, its SKILL.md body and the task as the first
  message. The tool waits for the chat to end and returns its final message; the chat closes when
  it is done and stays open when it fails. Cancel and `DELEGATE_MAX_RUN_SECS` close it.
- **`/expert:<id> task`** in a chat's message box: the composer lists the experts beside the
  agent's own commands, and sends the message as a request to run that expert with `run_expert`,
  so it works with every chat agent. An agent's own terminal has no such command.
- **Workflows are called the same way**: `run_workflow(workflow, input?)` and `list_workflows` on
  worki's MCP server, and `/workflow:<id> input` in a chat's message box. The tool starts a normal
  run in the caller's worktree (`workflows/ask.rs`), so it shows on the Workflows screen and under
  "Needs you". It waits for the run to end, also through a `wait_for: me`, and returns the last final
  message of a step. Only the user can give the OK; no tool does. Cancel stops the run. After
  `DELEGATE_MAX_RUN_SECS` the tool returns and the run goes on, as a workflow may wait for the
  user for hours. `ORCHESTRATOR_PROMPT` says to run a workflow only when the user asks for it.

### Workflows

- **A workflow is a YAML file**: `~/.worki/workflows/<id>.yaml`.

  ```yaml
  version: 1
  name: Ship Jira ticket
  steps:
    - expert: planner
      input: Take the oldest open PAY ticket in Jira.
    - prompt: Implement plan.md in small commits.
      agent: codex
      model: gpt-5
      effort: medium
    - parallel:
        - expert: reviewer
        - expert: test-writer
      on_failure: { back_to_step: 2, max: 3 }
    - wait_for: me
    - expert: merger
      on_failure: continue
  ```

  A step is an expert, a prompt with its own agent, model and effort, `wait_for: me`, or
  `parallel`: two or more expert or prompt steps that run at the same time. Without
  `on_failure` a failed step stops the run. `back_to_step` runs the steps from there again, at
  most `max` times; one more failure fails the run. Schedules are not in the YAML; they belong
  to jobs.
- **A workflow is checked when it is saved** (every expert and agent profile exists, every
  `back_to_step` points to an earlier step) and
  again when a step starts. A step whose expert
  or profile is gone fails with that message.
- **Steps share the worktree, not typed data.** Each step is a new chat session in the run's
  worktree, so it sees what the earlier steps changed. worki also gives it its own optional `input`
  and the latest final message of every step that ran before it, marked with the step's number, in
  the order they ended. So a plan still reaches the implementer after a review, without a file that
  could be committed by mistake. A step that runs again gets its own earlier message too. A
  `wait_for: me` has no message. The editor's graph and step settings name the steps the messages
  come from. What an expert reads and produces is part of its SKILL.md or the step's prompt; the
  YAML has no typed inputs or outputs.
- **A step passes or fails by the result line** (`RESULT_INSTRUCTION`, ADR 0020), which worki
  appends to every step's first message. A step that ends without one passes.
- **A `parallel` step's steps share the worktree too.** worki doesn't check that they change
  different files; the editor tells the user to take care of it. The step ends when all of them
  ended, and fails when one failed; its own `on_failure` applies, its steps have none. The later
  steps get all their final messages.
- **`wait_for: me`** sets the run to `waiting`, which shows under "Needs you" until the user
  continues or stops the run.
- **Each step runs through `start_chat`** and so through `Backend::launch` (ADR 0002). Job runs,
  workflow steps and `run_expert` start their chat and read its verdict through one module,
  `chat_task`: the agent check, the settings and the first message. The
  scheduler starts a step when the previous one ends; there is no second launch path. A step
  that passes closes its chat at once, like a `done` job run. A failed or waiting step keeps it
  open for the user until the run moves on to another step; a run that stops on a failure keeps
  the failed step's chat.

### Storage of definitions

- **Personal only.** Experts and workflows live in `~/.worki` (`~/.worki-dev` for a debug build,
  like the data folder), are discovered from the folders (like worktrees, ADR 0008) and are not
  in SQLite (`crates/worki-core/src/definitions`). A file that can't be read is left out of the
  lists and logged.
- **One resolver** (`definitions::resolve(kind, id)`) finds an expert or a workflow by id over a
  list of sources. Today the list has one source, `~/.worki`. References are ids, never paths. A repo source (`<repo>/.worki`) can be added later
  without a format change.
- Deleting a workflow that a job uses is refused, like deleting an expert that a workflow uses.
- **`version:`** in both formats lets a later format add fields and still read old files.

### Jobs

- **`JobSpec` gets an optional `workflow`** (a workflow id). With it, `prompt` and `profile_id`
  are empty; both now default, so old spec JSON reads as before and needs no data migration.
  Validation wants a prompt and an agent, or a workflow. A workflow job has no model, effort,
  permission mode or `reuse_session`; each step brings its own settings and session.
- **A job for several projects is one `jobs` row per project**, linked by a new `group_id`
  column (appended migration); a job saved before it, or on its own, is its own group. Key,
  kept worktree, cascade and scheduler from 0020 stay per row. `save_job` takes the group and its
  project ids: it saves a row per project and deletes the rows of projects no longer listed.
  The UI shows a group as one job; editing, pausing and deleting act on the whole group. Removing
  a project deletes only its row. Projects added later are not added to existing jobs.

### Runs

- **Table `workflow_runs`** (appended migration, `crates/worki-core/src/workflow_runs.rs`): id,
  project, worktree, workflow id (indexed, for pruning), an optional `job_run_id`, status,
  message, start, end and `seen`. `plan` is
  the workflow as it was at the start (id, name, source, hash, steps, input), so changing the
  file doesn't change a running run. `steps` is the JSON list of step runs: step index, the branch in a `parallel` step, attempt
  (for `back_to_step` loops), session id, agent profile, expert hash, status, message and the
  agent's final message for the later steps. A run started from a worktree ("Run a workflow…")
  has no job and no `job_runs` row. Runs are pruned like `job_runs` (200 per workflow, 90 days).
- **The runner** (`crates/worki-app/src/workflows/run.rs`) works in the jobs' 10 s tick: it reads
  each step's status from its chat with the same rules as a job run (ADR 0020), and the pure
  `workflow_runs::next` decides the next step. A step's first message is the expert's instructions
  or the prompt, the run's and the step's input, the earlier steps' final messages
  (`WorkflowRun::earlier_outputs`), and the result line. A `parallel` step starts a chat for each of
  its steps at the same time. Runs active when worki quit fail at start, except one waiting for the
  user's OK. A step's chat is forgotten when it ends, so worki doesn't reopen it at start; a removed
  worktree deletes its steps' chats too.
- **Run status** follows the steps: any step `waiting` → `waiting`; a step failure without
  `on_failure` → `failed`; the last step ends → `done`. A job run of a workflow job keeps no
  status of its own: the job-run queries read status, message, worktree, end and `seen` from its
  workflow run, so there is one copy. A run needs the user by the job-run rule (ADR 0020): it waits
  or failed, and is not `seen`. Each new step clears `seen`. Such runs, with or without a job,
  show under "Needs you".
- Recording source and hashes lets the UI show which copy ran, and lets a later repo source
  compare copies.

### Creating

- Experts and workflows are written the way commit messages and pull request descriptions are: a
  command from the settings (their own, as they need a stronger model; else the user's changed
  writing command), which gets its prompt in `WORKI_PROMPT`, runs once through `write_once`, in the
  isolation of the open worktree, or of the first project's checkout when none is open. Its prompts,
  "Experts" and "Workflows", are editable next to the git prompts; they take the user's request, the
  current file, and the agents, their models (and the experts) to pick from. The workflow prompt
  also says how a run works (new chats, the final message, the result line, what `wait_for: me`
  can't do), as a valid file can still be a useless workflow; keep it in step with the runner. worki
  checks the answer: a SKILL.md must parse and name a known agent, a workflow must parse. The user
  can edit the file after.
- **Change with an agent** is the same action for both, with the same button: one dialog asks
  what should change. An expert's SKILL.md is saved at once; a workflow's change lands in the
  editor, and the user checks it before saving. "Create with agent" on the Experts and Workflows
  screens makes a new one the same way; a new workflow is saved, then opens in the editor.
- The workflow editor shows the steps as a graph and as YAML, side by side or alone; both edit
  the same file.

### UI

- **Jobs** keeps today's table. The job dialog chooses "A prompt" or "A workflow"; for a
  workflow a dropdown replaces the prompt box and has "Create new…": saving the job creates a
  workflow with one "Wait for my OK" step, and the editor opens on it after the dialog closes. Projects are picked from a searchable list. A selected job opens a
  side panel with its runs, and the job form opens in that panel too; Save sits at the right of
  the screen header, as on the Workflows and Experts screens. Runs can be filtered by project; a run opens in the same panel.
- **Workflows** below Jobs is one screen: a list of the workflows beside
  their runs, or beside the open workflow's graph, YAML and step settings. A workflow can also be
  run in a worktree from the sidebar.
- **Experts** lists all experts with their agent, model and effort, which can be
  changed in place, and the SKILL.md.

## Changed

- Experts had a `permission` (`edit files` or `read only`). `read only` was Claude's `plan` mode, which
  stopped steps to have a plan approved, and no other agent could run it. Files that still have the
  key are read, and lose it when they are saved.

## Consequences

- Workflows run only while worki is open, like jobs.
- An expert or workflow can't be shared with a team yet; a teammate needs their own copy.
- Deleting an expert that a workflow uses is refused.
- Nothing stops a reviewing expert from changing files, except its instructions.
- A step can't hand structured data to later ones except through the worktree and its final
  message.
- The first messages grow with each step, as they carry every earlier step's final message.

## Open

- **Typed inputs and outputs** for steps, if the final message proves too loose.
- **A repo source** for team workflows, which must bring their experts with them.
- **`/expert` and `/workflow` in agents' terminals**, through each agent's own skills or commands.

## Don't break

- Every step starts through `start_chat` and `Backend::launch`; no per-agent case in the runner.
- Never write expert skills into the user's or the project's agent settings or skill folders.
- Find experts and workflows only through the resolver, by id. Never change an id after
  creation.
- Only append migrations (ADR 0008).
