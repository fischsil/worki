import type { ProjectIsolation } from "./api";

/** When a job runs: every `minutes`, or at `at` (HH:MM, local time) on `days` (0 = Monday). */
export type JobSchedule = { kind: "interval"; minutes: number } | { kind: "days"; days: number[]; at: string };

/** Where a run of a job in a git project works; a folder project has only the folder. */
export type JobPlace = { kind: "fresh"; base: string | null } | { kind: "same" } | { kind: "main" };

export interface JobSpec {
  name: string;
  prompt: string;
  profileId: string;
  model: string | null;
  effort: string | null;
  permissionMode: string | null;
  schedule: JobSchedule;
  place: JobPlace;
  isolation: ProjectIsolation;
  /** Run once at start when the run was due while worki was closed. */
  catchUp: boolean;
}

export interface Job extends JobSpec {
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

export function runNeedsUser(run: JobRun): boolean {
  return !run.seen && (run.status === "waiting" || run.status === "failed");
}
