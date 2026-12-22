import { useQueryClient } from "@tanstack/react-query";
import clsx from "clsx";
import { Check, ChevronRight, MessageSquare, Square, X } from "lucide-react";
import { useState } from "react";

import { api, errorMessage, runNeedsYou, type StepRun, type StepStatus, stepNumber, stepOf, type WorkflowRun } from "../lib/api";
import { jobProjectName, useOpenChat, whenLabel } from "../lib/jobs";
import { keys, useAgentNameOf, useExperts, useProjects, useWorkflowRuns } from "../lib/queries";
import { toast } from "../lib/toast";
import { NeedsYouBox, NeedsYouRow, StatusPill } from "./jobParts";
import { stepTitle } from "./WorkflowGraph";
import { Button, IconButton } from "./ui";


function useOpenStep() {
  const openChat = useOpenChat();
  return (run: WorkflowRun, step: StepRun) => {
    if (!step.sessionId || !step.profileId) return;
    if (!run.seen) api.dismissWorkflowRun(run.id).catch(() => {});
    return openChat({ projectId: run.projectId, worktreePath: run.worktreePath, profileId: step.profileId, sessionId: step.sessionId });
  };
}

export function WorkflowRuns() {
  const { data: runs = [] } = useWorkflowRuns();
  const needsYou = runs.filter(runNeedsYou);
  return (
    <>
      {needsYou.length > 0 && (
        <NeedsYouBox>
          {needsYou.map((run) => (
            <NeedsYouRow key={run.id} name={run.plan.name} run={run}>
              <RunActions run={run} dismiss />
            </NeedsYouRow>
          ))}
        </NeedsYouBox>
      )}
      {runs.length > 0 && (
        <section className="flex flex-col gap-2">
          <h2 className="text-[12px] font-semibold text-muted">Runs</h2>
          <div className="flex flex-col divide-y divide-line overflow-hidden rounded-lg border border-line">
            {runs.map((run) => (
              <RunRow key={run.id} run={run} />
            ))}
          </div>
        </section>
      )}
    </>
  );
}

function RunRow({ run }: { run: WorkflowRun }) {
  const [toggled, setOpen] = useState<boolean | null>(null);
  const open = toggled ?? runNeedsYou(run);
  const { data: projects = [] } = useProjects();
  const projectName = jobProjectName(projects.find((p) => p.id === run.projectId));
  const worktree = run.worktreePath.split("/").pop();
  const where = worktree && worktree !== projectName ? `${projectName} · ${worktree}` : projectName;

  return (
    <div className="flex flex-col">
      <button className="flex items-start gap-2.5 px-3 py-2.5 text-left hover:bg-hover" onClick={() => setOpen(!open)}>
        <ChevronRight size={13} className={clsx("mt-1 shrink-0 text-faint transition-transform", open && "rotate-90")} />
        <span className="flex min-w-0 flex-1 flex-col gap-0.5">
          <span className="flex min-w-0 items-center gap-2">
            <span className="truncate font-semibold">{run.plan.name}</span>
            <StatusPill run={run} />
          </span>
          <StepDots run={run} />
          {run.message && <span className="truncate text-[12px] text-muted">{run.message}</span>}
        </span>
        <span className="flex max-w-[40%] shrink-0 flex-col items-end gap-0.5 text-[11px] text-muted">
          <span>{whenLabel(run.startedAt)}</span>
          <span className="max-w-full truncate">{where}</span>
        </span>
      </button>
      {open && <RunSteps run={run} className="px-3 pb-3 pl-[34px]" />}
    </div>
  );
}

const DOT: Record<StepStatus, string> = {
  done: "bg-added",
  running: "bg-warn animate-pulse",
  waiting: "bg-warn",
  failed: "bg-removed",
  skipped: "bg-faint/40",
};
const WORST: StepStatus[] = ["failed", "waiting", "running", "done", "skipped"];

/** One dot per step of the plan, in the colour of its latest try; parallel steps show their worst branch. */
function StepDots({ run }: { run: WorkflowRun }) {
  const { data: experts = [] } = useExperts();
  const agentName = useAgentNameOf();
  return (
    <span className="flex items-center gap-1 py-0.5">
      {run.plan.steps.map((step, i) => {
        const latest = new Map(run.steps.filter((s) => s.step === i).map((s) => [s.branch, s.status]));
        const status = WORST.find((w) => [...latest.values()].includes(w));
        const title = `${i + 1}. ${stepTitle(step, experts, agentName)}: ${status ?? "not reached"}`;
        return (
          <span key={i} title={title} aria-label={title} className={clsx("size-2 rounded-full", status ? DOT[status] : "border border-faint/60")} />
        );
      })}
    </span>
  );
}

/** A workflow run's steps, with their chats and the OK and stop actions. */
export function RunSteps({ run, className }: { run: WorkflowRun; className?: string }) {
  const { data: experts = [] } = useExperts();
  const agentName = useAgentNameOf();
  const openStep = useOpenStep();
  return (
    <div className={clsx("flex flex-col", className)}>
      {run.steps.map((s, i) => {
        const plan = stepOf(run.plan.steps, s);
        return (
          <div key={i} className="flex min-h-8 items-center gap-2 text-[12px]">
            <span className="relative flex w-[22px] shrink-0 items-center justify-center self-stretch">
              <span className={clsx("absolute left-1/2 w-0.5 -translate-x-1/2 bg-faint/40", i === 0 ? "top-1/2" : "top-0", i === run.steps.length - 1 ? "bottom-1/2" : "bottom-0")} />
              <span
                className={clsx(
                  "relative flex h-[18px] min-w-[18px] items-center justify-center rounded-full px-1 text-[10px] font-semibold text-white tabular-nums",
                  DOT[s.status],
                  s.status === "skipped" && "text-muted",
                )}
              >
                {stepNumber(s.step, run.plan.steps[s.step]?.kind === "parallel" ? s.branch : null)}
              </span>
            </span>
            <span className="min-w-0 flex-1 truncate">
              <span className="font-medium">{plan ? stepTitle(plan, experts, agentName) : "Removed step"}</span>
              {s.attempt > 1 && <span className="text-faint"> · try {s.attempt}</span>}
              {s.message && <span className="text-muted"> · {s.message}</span>}
            </span>
            <StatusPill run={s} />
            {s.sessionId ? (
              <IconButton label="Open the step's chat" onClick={() => openStep(run, s)}>
                <MessageSquare size={13} />
              </IconButton>
            ) : (
              <span className="w-5 shrink-0" />
            )}
          </div>
        );
      })}
      <div className="mt-1 flex gap-2">
        <RunActions run={run} />
      </div>
    </div>
  );
}

/** OK and stop, for the run's state, and dismiss where asked. */
function RunActions({ run, dismiss = false }: { run: WorkflowRun; dismiss?: boolean }) {
  const qc = useQueryClient();
  const current = run.steps.at(-1);
  const waitsForOk = run.status === "waiting" && current && stepOf(run.plan.steps, current)?.kind === "waitForMe";
  const act = async (action: () => Promise<unknown>) => {
    try {
      await action();
      await qc.invalidateQueries({ queryKey: keys.workflowRuns });
      await qc.invalidateQueries({ queryKey: keys.jobs });
    } catch (e) {
      toast(errorMessage(e), "error");
    }
  };
  return (
    <>
      {waitsForOk && (
        <Button small variant="primary" onClick={() => act(() => api.approveWorkflowRun(run.id))}>
          <Check size={12} /> OK, continue
        </Button>
      )}
      {(run.status === "running" || run.status === "waiting") && (
        <Button small onClick={() => act(() => api.stopWorkflowRun(run.id))}>
          <Square size={11} /> Stop
        </Button>
      )}
      {dismiss && run.status === "failed" && !run.seen && (
        <Button small variant="ghost" onClick={() => act(() => api.dismissWorkflowRun(run.id))}>
          <X size={12} /> Dismiss
        </Button>
      )}
    </>
  );
}
