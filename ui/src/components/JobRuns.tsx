import clsx from "clsx";
import { ArrowLeft, MessageSquare } from "lucide-react";
import { useState } from "react";

import { type JobOverview, type JobRun, runNeedsUser } from "../lib/api";
import { type JobGroup, jobProjectName, useDismissRun, useOpenRun, whenLabel } from "../lib/jobs";
import { useJobWorkflowRun, useProjects } from "../lib/queries";
import { RunDuration, StatusPill, useRuns } from "./jobParts";
import { RunSteps } from "./WorkflowRuns";
import { Button, IconButton, Select } from "./ui";

/** A job's runs in all its projects, under its form; a run opens in their place. */
export function JobRuns({ group }: { group: JobGroup }) {
  const { data: projects = [] } = useProjects();
  const [project, setProject] = useState("");
  const [openRun, setOpenRun] = useState<string | null>(null);
  const { runs, all, showAll } = useRuns(group);
  const memberOf = (r: JobRun) => group.members.find((m) => m.id === r.jobId) ?? group;
  const shown = runs.filter((r) => !project || memberOf(r).projectId === project);
  const opened = runs.find((r) => r.id === openRun);
  const projectName = (job: JobOverview) => jobProjectName(projects.find((p) => p.id === job.projectId));

  return (
    <section className="flex flex-col gap-3 border-t border-line pt-4">
      <div className="flex items-center gap-2">
        {opened && (
          <IconButton label="Back to the runs" onClick={() => setOpenRun(null)}>
            <ArrowLeft size={14} />
          </IconButton>
        )}
        <h3 className="flex-1 text-[12px] font-semibold text-muted">{opened ? "Run" : "Runs"}</h3>
        {!opened && group.members.length > 1 && (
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
      {opened ? (
        <RunDetail job={memberOf(opened)} run={opened} projectName={projectName(memberOf(opened))} />
      ) : (
        <>
          <div className="flex flex-col divide-y divide-line overflow-hidden rounded-md border border-line">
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
            runs.length > 0 && (
              <Button small variant="ghost" className="self-start" onClick={showAll}>
                Earlier runs
              </Button>
            )
          )}
        </>
      )}
    </section>
  );
}

function RunDetail({ job, run, projectName }: { job: JobOverview; run: JobRun; projectName: string }) {
  const openRun = useOpenRun();
  const dismissRun = useDismissRun();
  const { data: workflowRun } = useJobWorkflowRun(job.workflow ? run.id : null);
  return (
    <div className="flex flex-col gap-3">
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
