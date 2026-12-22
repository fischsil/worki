import type { ProjectIsolation, SessionInfo } from "./api";

/** A chat that works or waits, as far as job runs care. */
export type LiveChat = Pick<SessionInfo, "id" | "activity" | "attention">;

/** When a job runs: every `minutes`, or at `at` (HH:MM, local time) on `days` (0 = Monday). */
export type JobSchedule = { kind: "interval"; minutes: number } | { kind: "days"; days: number[]; at: string };

/** Where a run of a job in a git project works; a folder project has only the folder. */
export type JobPlace = { kind: "fresh"; base: string | null } | { kind: "same" } | { kind: "main" };

export interface JobSpec {
  name: string;
  prompt: string;
  profileId: string;
  /** The id of the workflow the job runs, in place of a prompt and an agent. */
  workflow?: string | null;
  model: string | null;
  effort: string | null;
  permissionMode: string | null;
  schedule: JobSchedule;
  place: JobPlace;
  isolation: ProjectIsolation;
  /** Run once at start when the run was due while worki was closed. */
  catchUp: boolean;
  /** Each run goes on with the last run's conversation; not with a fresh worktree. */
  reuseSession: boolean;
}

export interface Job extends JobSpec {
  /** One job for several projects is a job per project with the same group. */
  groupId: string;
  id: string;
  /** Unique in its project; the job's branches start with `job/<key>/`. */
  key: string;
  projectId: string;
  enabled: boolean;
  nextRunAt: number | null;
  worktreePath: string | null;
  createdAt: number;
}

export type RunStatus = "running" | "waiting" | "done" | "failed" | "skipped";

export interface JobRun {
  id: string;
  jobId: string;
  startedAt: number;
  finishedAt: number | null;
  status: RunStatus;
  message: string | null;
  sessionId: string | null;
  worktreePath: string | null;
  seen: boolean;
}

export interface JobOverview extends Job {
  runs: JobRun[];
}

/** A job or workflow run that waits for the user or failed, and that the user hasn't opened since. */
export function runNeedsUser(run: Pick<JobRun, "status" | "seen">): boolean {
  return !run.seen && (run.status === "waiting" || run.status === "failed");
}

/** A finished run whose chat the user went on with works or waits again, as its chat does. */
export function liveRun(run: JobRun, chats: LiveChat[]): JobRun {
  if (run.finishedAt === null || !run.sessionId) return run;
  const chat = chats.find((c) => c.id === run.sessionId);
  if (!chat) return run;
  if (chat.activity !== "waiting") return { ...run, status: "running" };
  return { ...run, status: "waiting", message: chat.attention ?? run.message };
}

export const withLiveRuns = (jobs: JobOverview[], chats: LiveChat[]): JobOverview[] =>
  jobs.map((job) => ({ ...job, runs: liveRuns(job.runs, chats) }));

/** Runs come newest first; of runs that share a session, only the newest follows its chat. */
export function liveRuns(runs: JobRun[], chats: LiveChat[]): JobRun[] {
  const followed = new Set<string>();
  return runs.map((run) => {
    if (!run.sessionId || followed.has(run.sessionId)) return run;
    followed.add(run.sessionId);
    return liveRun(run, chats);
  });
}
