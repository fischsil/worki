import { api, isGit, runNeedsYou, type WorkflowRun } from "../lib/api";
import { jobProjectName, useDismissWorkflowRun, whenLabel } from "../lib/jobs";
import { keys, useProjects, useWorkflowRuns, useWorkflows } from "../lib/queries";
import { useUi } from "../lib/store";
import { plural } from "../lib/text";
import { useAct } from "../lib/useAct";
import { StatusPill } from "./jobParts";
import { MobileCard, MobilePage, MobileSection } from "./MobileCards";
import { Button, ProjectLabel } from "./ui";
import { StepDots, useOpenStep, waitsForYourOk } from "./WorkflowRuns";

/** Workflow runs that wait for you or failed; runs a job started show with the job instead. */
export function useWorkflowRunsNeedingYou() {
  const { data: runs = [] } = useWorkflowRuns();
  return runs.filter((r) => r.jobRunId === null && runNeedsYou(r));
}

/** Runs and starts workflows; they are written on a bigger screen. */
export function MobileWorkflows() {
  const { data: workflows = [], isFetched } = useWorkflows();
  const { data: runs = [] } = useWorkflowRuns();
  const { data: projects = [] } = useProjects();
  const openDialog = useUi((s) => s.openDialog);
  const project = projects.find(isGit);
  return (
    <MobilePage title="Workflows" className="gap-4">
      <MobileSection title="Workflows">
        {workflows.map((w) => (
          <MobileCard key={w.id} onOpen={() => project && openDialog({ kind: "runWorkflow", projectId: project.id, path: "", workflowId: w.id })}>
            <div className="flex min-w-0 items-center gap-2">
              <span className="flex min-w-0 flex-1 flex-col">
                <span className="truncate text-[15px] font-semibold">{w.name}</span>
                <span className="text-[12px] text-muted">{plural(w.steps.length, "step")}</span>
              </span>
              {project && <Button variant="primary">Run</Button>}
            </div>
          </MobileCard>
        ))}
        {isFetched && workflows.length === 0 && (
          <p className="px-1 py-4 text-[13px] text-faint">No workflows yet. Write one in worki on a computer.</p>
        )}
      </MobileSection>
      {runs.length > 0 && (
        <MobileSection title="Runs">
          {runs.map((run) => (
            <WorkflowRunCard key={run.id} run={run} />
          ))}
        </MobileSection>
      )}
    </MobilePage>
  );
}

export function WorkflowRunCard({ run }: { run: WorkflowRun }) {
  const { data: projects = [] } = useProjects();
  const openStep = useOpenStep();
  const dismiss = useDismissWorkflowRun();
  const act = useAct(keys.workflowRuns, keys.jobs);
  const chat = [...run.steps].reverse().find((s) => s.sessionId);
  const open = () => chat && openStep(run, chat);
  const active = run.status === "running" || run.status === "waiting";
  return (
    <MobileCard warn={runNeedsYou(run)} onOpen={open}>
      <div className="flex min-w-0 items-center gap-2">
        <ProjectLabel name={jobProjectName(projects.find((p) => p.id === run.projectId))} />
        <span className="shrink-0 text-[12px] text-muted">{whenLabel(run.startedAt)}</span>
      </div>
      <div className="flex min-w-0 items-center gap-2">
        <span className="min-w-0 flex-1 truncate text-[15px] font-semibold">{run.plan.name}</span>
        <StatusPill run={run} />
      </div>
      <StepDots run={run} />
      {run.message && <span className="line-clamp-3 text-[13px] text-muted">{run.message}</span>}
      {(active || runNeedsYou(run) || chat) && (
        <div className="flex gap-2 pt-1" onClick={(e) => e.stopPropagation()}>
          {active && (
            <Button className="flex-1" onClick={() => act(() => api.stopWorkflowRun(run.id))}>
              Stop
            </Button>
          )}
          {run.status === "failed" && !run.seen && (
            <Button className="flex-1" onClick={() => dismiss(run.id)}>
              Dismiss
            </Button>
          )}
          {waitsForYourOk(run) ? (
            <Button variant="primary" className="flex-1" onClick={() => act(() => api.approveWorkflowRun(run.id))}>
              OK, continue
            </Button>
          ) : (
            chat && (
              <Button variant="primary" className="flex-1" onClick={open}>
                Open
              </Button>
            )
          )}
        </div>
      )}
    </MobileCard>
  );
}
