import clsx from "clsx";
import { ArrowLeft, MessageSquare, Pause, Pencil, Play, X } from "lucide-react";
import { useState } from "react";

import { type JobOverview, type JobRun, runNeedsUser } from "../lib/api";
import { type JobGroup, jobProjectName, placeLabel, scheduleLabel, useDismissRun, useOpenRun, whenLabel } from "../lib/jobs";
import { useAllRunsOf, useJobTarget, useJobWorkflowRun, useProjects } from "../lib/queries";
import { useUi } from "../lib/store";
import { RunDuration, StatusPill, useJobActions } from "./jobParts";
import { RunSteps } from "./WorkflowRuns";
import { Button, IconButton, Select } from "./ui";

/** The selected job beside the table: what it does, its runs in all its projects, and one run. */
export function JobPanel({ group, onClose }: { group: JobGroup; onClose: () => void }) {
  const openDialog = useUi((s) => s.openDialog);
  const { data: projects = [] } = useProjects();
  const target = useJobTarget(group);
  const { toggle, run } = useJobActions(group);
  const [project, setProject] = useState("");
  const [openRun, setOpenRun] = useState<string | null>(null);
  const { runs, all, showAll } = useGroupRuns(group);
  const memberOf = (r: JobRun) => group.members.find((m) => m.id === r.jobId) ?? group;
  const shown = runs.filter((r) => !project || memberOf(r).projectId === project);
  const opened = runs.find((r) => r.id === openRun);
  const projectName = (job: JobOverview) => jobProjectName(projects.find((p) => p.id === job.projectId));

  return (
    <aside className="flex w-[380px] shrink-0 flex-col border-l border-line bg-panel/40 text-[13px]">
      <header className="flex h-11 shrink-0 items-center gap-2 border-b border-line px-3">
        {opened ? (
          <IconButton label="Back to the runs" onClick={() => setOpenRun(null)}>
            <ArrowLeft size={14} />
          </IconButton>
        ) : null}
        <h2 className="min-w-0 flex-1 truncate font-semibold">{group.name}</h2>
        <IconButton label="Close" onClick={onClose}>
          <X size={14} />
        </IconButton>
      </header>
      {opened ? (
        <RunDetail job={memberOf(opened)} run={opened} projectName={projectName(memberOf(opened))} />
      ) : (
        <div className="flex min-h-0 flex-1 flex-col gap-3 overflow-y-auto p-3">
          <p className="line-clamp-4 text-xs text-muted">{target.text}</p>
          <dl className="grid grid-cols-[80px_minmax(0,1fr)] gap-x-3 gap-y-1 text-xs">
            <dt className="text-faint">{group.workflow ? "Workflow" : "Agent"}</dt>
            <dd className="truncate">{group.workflow ? target.agent : `${target.agent} · ${target.detail}`}</dd>
            <dt className="text-faint">Runs</dt>
            <dd className="truncate">{scheduleLabel(group.schedule)}</dd>
            <dt className="text-faint">Works in</dt>
            <dd className="truncate">{placeLabel(group, projects.find((p) => p.id === group.projectId))}</dd>
          </dl>
          <div className="flex flex-wrap gap-2">
            <Button small onClick={() => run.mutate()}>
              <Play size={12} /> Run now
            </Button>
            <Button small onClick={() => openDialog({ kind: "job", jobId: group.id, projectId: group.projectId })}>
              <Pencil size={12} /> Edit
            </Button>
            <Button small variant="ghost" onClick={() => toggle.mutate()}>
              {group.enabled ? <Pause size={12} /> : <Play size={12} />} {group.enabled ? "Pause" : "Turn on"}
            </Button>
          </div>
          <div className="flex items-center gap-2">
            <h3 className="flex-1 text-[12px] font-semibold text-muted">Runs</h3>
            {group.members.length > 1 && (
              <Select className="h-7 text-xs" value={project} onChange={(e) => setProject(e.target.value)} aria-label="Project">
                <option value="">All projects</option>
                {group.members.map((m) => (
                  <option key={m.id} value={m.projectId}>
                    {projectName(m)}
                  </option>
                ))}
              </Select>
            )}
          </div>
          <div className="flex flex-col divide-y divide-line rounded-md border border-line">
            {shown.map((r) => (
              <button
                key={r.id}
                className="grid grid-cols-[minmax(0,1fr)_auto] items-center gap-x-2 px-2.5 py-1.5 text-left hover:bg-hover"
                onClick={() => setOpenRun(r.id)}
              >
                <span className="truncate text-xs">
                  {whenLabel(r.startedAt)}
                  <span className="text-muted"> · {projectName(memberOf(r))}</span>
                </span>
                <StatusPill run={r} />
                <span className="col-span-2 truncate text-[11px] text-muted">{r.message ?? ""}</span>
              </button>
            ))}
            {shown.length === 0 && <p className="px-2.5 py-3 text-xs text-faint">No runs yet.</p>}
          </div>
          {all ? (
            <p className="text-[11px] text-faint">worki keeps the last 200 runs of the past 90 days.</p>
          ) : (
            <Button small variant="ghost" className="self-start" onClick={showAll}>
              Earlier runs
            </Button>
          )}
        </div>
      )}
    </aside>
  );
}

function useGroupRuns(group: JobGroup) {
  const [wanted, setWanted] = useState(false);
  const data = useAllRunsOf(
    group.members.map((m) => m.id),
    wanted,
  );
  const all = wanted && !!data;
  return { runs: all ? data : group.runs, all, showAll: () => setWanted(true) };
}

function RunDetail({ job, run, projectName }: { job: JobOverview; run: JobRun; projectName: string }) {
  const openRun = useOpenRun();
  const dismissRun = useDismissRun();
  const { data: workflowRun } = useJobWorkflowRun(job.workflow ? run.id : null);
  return (
    <div className="flex min-h-0 flex-1 flex-col gap-3 overflow-y-auto p-3">
      <div className="flex items-center gap-2">
        <StatusPill run={run} />
        <RunDuration run={run} className="text-xs" />
      </div>
      <dl className="grid grid-cols-[80px_minmax(0,1fr)] gap-x-3 gap-y-1 text-xs">
        <dt className="text-faint">Started</dt>
        <dd>{whenLabel(run.startedAt)}</dd>
        <dt className="text-faint">Project</dt>
        <dd className="truncate">{projectName}</dd>
        {run.worktreePath && (
          <>
            <dt className="text-faint">Worktree</dt>
            <dd className="truncate font-mono">{run.worktreePath.split("/").pop()}</dd>
          </>
        )}
      </dl>
      {run.message && <p className={clsx("text-xs whitespace-pre-wrap", run.status === "failed" && "text-removed")}>{run.message}</p>}
      {workflowRun && <RunSteps run={workflowRun} />}
      <div className="flex gap-2">
        {!job.workflow && run.worktreePath && (
          <Button small variant="primary" onClick={() => openRun(job, run)}>
            <MessageSquare size={12} /> Open chat
          </Button>
        )}
        {runNeedsUser(run) && !workflowRun && (
          <Button small variant="ghost" onClick={() => dismissRun(run.id)}>
            Dismiss
          </Button>
        )}
      </div>
    </div>
  );
}
