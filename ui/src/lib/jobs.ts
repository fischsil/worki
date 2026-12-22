import { useQueryClient } from "@tanstack/react-query";

import {
  api,
  errorMessage,
  type Job,
  type JobOverview,
  type JobPlace,
  type JobRun,
  type JobSchedule,
  type JobSpec,
  type Project,
  type RunStatus,
  runNeedsUser,
  type SessionInfo,
} from "./api";
import { keys } from "./queries";
import { dayAndTime, timeOfDay } from "./time";
import { useUi } from "./store";
import { toast } from "./toast";
import { useAct } from "./useAct";

export const DAY_NAMES = ["Monday", "Tuesday", "Wednesday", "Thursday", "Friday", "Saturday", "Sunday"];
const SHORT_DAYS = ["Mon", "Tue", "Wed", "Thu", "Fri", "Sat", "Sun"];
export const WEEKDAYS = [0, 1, 2, 3, 4];
export const EVERY_DAY = [0, 1, 2, 3, 4, 5, 6];

export function dayPreset(days: number[]): "daily" | "weekdays" | "weekly" {
  const sorted = [...days].sort();
  const same = (a: number[]) => a.length === sorted.length && a.every((d, i) => d === sorted[i]);
  return same(EVERY_DAY) ? "daily" : same(WEEKDAYS) ? "weekdays" : "weekly";
}

/** "5 min", "hour", "3 hours". */
export const intervalName = (minutes: number) =>
  minutes % 60 !== 0 ? `${minutes} min` : minutes === 60 ? "hour" : `${minutes / 60} hours`;

export function scheduleLabel(s: JobSchedule): string {
  if (s.kind === "interval") return s.minutes === 60 ? "Hourly" : `Every ${intervalName(s.minutes)}`;
  const preset = dayPreset(s.days);
  if (preset === "daily") return `Daily ${s.at}`;
  if (preset === "weekdays") return `Weekdays ${s.at}`;
  return `${[...s.days].sort().map((d) => SHORT_DAYS[d]).join(", ")} ${s.at}`;
}

export function placeLabel(job: JobSpec, project: Project | undefined): string {
  const session = job.reuseSession ? ", same session" : "";
  return `${plainPlaceLabel(job.place, project)}${session}`;
}

function plainPlaceLabel(place: JobPlace, project: Project | undefined): string {
  if (project?.kind === "folder") return "folder";
  if (place.kind === "main") return "main checkout";
  if (place.kind === "same") return "same worktree";
  return "fresh worktree";
}

/** "14:00", "Tomorrow 08:30", "Fri 16:00" or "Dec 24 09:00". */
export function whenLabel(ts: number): string {
  const d = new Date(ts * 1000);
  const time = timeOfDay.format(d);
  const today = new Date();
  const days = Math.round(
    (new Date(d.getFullYear(), d.getMonth(), d.getDate()).getTime() -
      new Date(today.getFullYear(), today.getMonth(), today.getDate()).getTime()) /
      86_400_000,
  );
  if (days === 0) return `Today ${time}`;
  if (days === 1) return `Tomorrow ${time}`;
  if (days === -1) return `Yesterday ${time}`;
  if (days > 1 && days < 7) return `${SHORT_DAYS[(d.getDay() + 6) % 7]} ${time}`;
  return dayAndTime.format(d);
}

export const STATUS_LABEL: Record<RunStatus, string> = {
  running: "running",
  waiting: "waiting for you",
  done: "done",
  failed: "failed",
  skipped: "skipped",
};

export const STATUS_CLASS: Record<RunStatus, string> = {
  running: "bg-accent/15 text-accent",
  waiting: "bg-warn/15 text-warn",
  done: "bg-added/15 text-added",
  failed: "bg-removed/15 text-removed",
  skipped: "bg-hover text-muted",
};


export function isJobWorktree(job: JobOverview, path: string, branch: string | null): boolean {
  if (job.worktreePath === path || job.runs.some((r) => r.worktreePath === path)) return true;
  return !!branch?.startsWith(`job/${job.key}/`);
}

export const runningJobCount = (jobs: JobOverview[]) =>
  jobs.filter((j) => j.runs.some((r) => r.status === "running")).length;

export const runsNeedingUser = (jobs: JobOverview[]) =>
  jobs.flatMap((job) => job.runs.filter(runNeedsUser).map((run) => ({ job, run })));

export const needsUserCount = (jobs: JobOverview[]) => runsNeedingUser(jobs).length;

export const byNextRun = (a: JobOverview, b: JobOverview) => (a.nextRunAt ?? Infinity) - (b.nextRunAt ?? Infinity);

export const jobProjectName = (project: Project | undefined) => project?.name ?? "Removed project";

/** The dot a job shows in lists: what needs the user first, then its latest run. */
export function jobDot(job: JobOverview): string {
  if (job.runs.some((r) => runNeedsUser(r) && r.status === "failed")) return "bg-removed";
  if (job.runs.some(runNeedsUser)) return "bg-warn";
  if (!job.enabled) return "bg-faint";
  const last = job.runs[0];
  if (last?.status === "running") return "bg-accent";
  if (last?.status === "done") return "bg-added";
  return "bg-faint";
}

/** What a job's row says: its active run, else when it runs next. */
export function jobStatusText(job: JobOverview): string {
  const last = job.runs[0];
  if (last?.status === "running" || last?.status === "waiting") return last.status;
  return job.enabled && job.nextRunAt ? whenLabel(job.nextRunAt) : "paused";
}

export function useDismissWorkflowRun() {
  const act = useAct(keys.workflowRuns, keys.jobs);
  return (id: string) => act(() => api.dismissWorkflowRun(id));
}

export function useDismissRun() {
  const qc = useQueryClient();
  return (id: string) => api.dismissJobRun(id).then(() => qc.invalidateQueries({ queryKey: keys.jobs }));
}

export interface Chat {
  projectId: string;
  worktreePath: string;
  profileId: string;
  sessionId: string;
}

/** Shows a run's chat, reopening it when it was closed. */
export function useOpenChat() {
  const qc = useQueryClient();
  const select = useUi((s) => s.select);
  const setActive = useUi((s) => s.setActiveSession);
  return async ({ projectId, worktreePath, profileId, sessionId }: Chat) => {
    const sessions = await api.listSessions();
    const session = sessions.find((s) => s.id === sessionId);
    if (session?.state.kind !== "running") {
      try {
        if (session) await api.closeSession(session.id);
        const info = await api.spawnChatSession(projectId, worktreePath, profileId, sessionId);
        qc.setQueryData<SessionInfo[]>(keys.sessions, (old) => [...(old ?? []).filter((s) => s.id !== info.id), info]);
      } catch (e) {
        toast(`Couldn't reopen the chat: ${errorMessage(e)}`);
      }
    }
    select(projectId, worktreePath);
    setActive(worktreePath, sessionId);
  };
}

/** Shows the run's session; the run then no longer needs the user. */
export function useOpenRun() {
  const select = useUi((s) => s.select);
  const dismiss = useDismissRun();
  const openChat = useOpenChat();
  return async (job: Job, run: JobRun) => {
    if (!run.worktreePath) return;
    if (runNeedsUser(run)) dismiss(run.id).catch(() => {});
    if (run.sessionId) {
      await openChat({ projectId: job.projectId, worktreePath: run.worktreePath, profileId: job.profileId, sessionId: run.sessionId });
    } else {
      select(job.projectId, run.worktreePath);
    }
  };
}

/** One job for several projects: its first job, with the runs of all its jobs. */
export interface JobGroup extends JobOverview {
  members: JobOverview[];
}

export function groupJobs(jobs: JobOverview[]): JobGroup[] {
  const groups = new Map<string, JobOverview[]>();
  for (const job of jobs) groups.set(job.groupId, [...(groups.get(job.groupId) ?? []), job]);
  return [...groups.values()].map((members) => ({
    ...members[0],
    enabled: members.some((m) => m.enabled),
    nextRunAt: members.map((m) => m.nextRunAt).reduce((a, b) => (a === null || (b !== null && b < a) ? b : a)),
    runs: members.flatMap((m) => m.runs).sort((a, b) => b.startedAt - a.startedAt),
    members,
  }));
}

export const membersOf = (job: JobOverview): JobOverview[] => ("members" in job ? (job as JobGroup).members : [job]);
