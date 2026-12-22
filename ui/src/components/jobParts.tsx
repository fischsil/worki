import { useMutation, useQueryClient } from "@tanstack/react-query";
import clsx from "clsx";
import { BellRing } from "lucide-react";
import { type ReactNode, useState } from "react";

import { api, errorMessage, type JobOverview, type JobRun } from "../lib/api";
import { membersOf, STATUS_CLASS, STATUS_LABEL, whenLabel } from "../lib/jobs";
import { ask as confirm } from "../lib/native";
import { keys, useAllRunsOf } from "../lib/queries";
import { elapsed, useNow } from "../lib/time";
import { toast } from "../lib/toast";
import { Switch } from "./ui";

export const lastRunOf = (job: JobOverview): JobRun | undefined =>
  job.runs.find((r) => r.status !== "skipped") ?? job.runs[0];

export function useJobActions(job: JobOverview) {
  const qc = useQueryClient();
  const refresh = () => qc.invalidateQueries({ queryKey: keys.jobs });
  const onError = (e: unknown) => toast(errorMessage(e));
  const ids = membersOf(job).map((m) => m.id);
  const each = (action: (id: string) => Promise<unknown>) => () => Promise.all(ids.map(action));
  const toggle = useMutation({ mutationFn: each((id) => api.setJobEnabled(id, !job.enabled)), onSuccess: refresh, onError });
  const run = useMutation({
    mutationFn: each(api.runJobNow),
    onSuccess: () => {
      refresh();
      toast(`${job.name} started.`, "info");
    },
    onError,
  });
  const deletion = useMutation({ mutationFn: each(api.deleteJob), onSuccess: refresh, onError });
  async function confirmRemove() {
    const ok = await confirm(
      `Delete "${job.name}"?\n\nIts runs and the agents' conversations from them are deleted for good. Running runs stop. Worktrees the job made stay.`,
      { title: "Delete job", kind: "warning", okLabel: "Delete" },
    );
    if (ok) deletion.mutate();
  }
  return { toggle, run, remove: confirmRemove };
}

export function JobSwitch({ job }: { job: JobOverview }) {
  const { toggle } = useJobActions(job);
  return (
    <span className="flex" onClick={(e) => e.stopPropagation()}>
      <Switch checked={job.enabled} onChange={() => toggle.mutate()} label={job.enabled ? "Pause job" : "Turn job on"} />
    </span>
  );
}

/** A job's latest runs, and all that worki keeps once asked for. */
export function useRuns(job: JobOverview) {
  const [wanted, setWanted] = useState(false);
  const data = useAllRunsOf(
    membersOf(job).map((m) => m.id),
    wanted,
  );
  const all = wanted && !!data;
  return { runs: all ? data : job.runs, all, showAll: () => setWanted(true) };
}

export function RunDuration({ run, className }: { run: JobRun; className?: string }) {
  const now = useNow(run.finishedAt === null);
  if (run.status === "skipped") return <span />;
  return (
    <span className={clsx("text-muted tabular-nums", className)} title="Duration">
      {elapsed(run.startedAt * 1000, run.finishedAt === null ? now : run.finishedAt * 1000)}
    </span>
  );
}

export function StatusPill({ run }: { run: Pick<JobRun, "status"> }) {
  return (
    <span className={clsx("rounded-full px-2 py-0.5 text-[11px] whitespace-nowrap", STATUS_CLASS[run.status])}>
      {STATUS_LABEL[run.status]}
    </span>
  );
}

/** The "Needs you" box on top of the Jobs and Workflows screens. */
export function NeedsYouBox({ children }: { children: ReactNode }) {
  return (
    <div className="rounded-lg bg-warn/8 p-2">
      <div className="flex items-center gap-1.5 px-1 pb-1 text-[11px] font-semibold tracking-wide text-warn uppercase">
        <BellRing size={11} /> Needs you
      </div>
      {children}
    </div>
  );
}

export function NeedsYouRow({ name, run, children }: { name: string; run: Pick<JobRun, "status" | "startedAt" | "message">; children: ReactNode }) {
  return (
    <div className="flex items-center gap-3 rounded-md px-1 py-1 text-xs hover:bg-hover">
      <span className="w-40 min-w-20 shrink truncate font-medium">{name}</span>
      <StatusPill run={run} />
      <span className="min-w-0 flex-1 truncate text-muted">
        {whenLabel(run.startedAt)}
        {run.message ? ` · ${run.message}` : ""}
      </span>
      <span className="flex shrink-0 gap-1.5 whitespace-nowrap">{children}</span>
    </div>
  );
}
