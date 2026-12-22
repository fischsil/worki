import { useQueryClient } from "@tanstack/react-query";
import clsx from "clsx";
import { BellRing, Check, ChevronRight, MessageSquare, Square, X } from "lucide-react";
import { type ReactNode, useState } from "react";

import { api, errorMessage, type StepRun, stepNumber, stepOf, type WorkflowRun } from "../lib/api";
import { jobProjectName, useOpenChat, whenLabel } from "../lib/jobs";
import { keys, useAgentNameOf, useExperts, useProjects, useWorkflowRuns } from "../lib/queries";
import { toast } from "../lib/toast";
import { StatusPill } from "./jobParts";
import { stepTitle } from "./WorkflowGraph";
import { Button, IconButton } from "./ui";

export const runNeedsYou = (r: WorkflowRun) => r.status === "waiting" || (r.status === "failed" && !r.seen);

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
  const recent = runs.filter((r) => !runNeedsYou(r));
  return (
    <>
      {needsYou.length > 0 && (
        <RunGroup title="Needs you" className="bg-warn/8 text-warn" icon={<BellRing size={11} />} runs={needsYou} />
      )}
      {recent.length > 0 && <RunGroup title="Recent runs" className="text-muted" runs={recent} />}
    </>
  );
}

function RunGroup({ title, icon, className, runs }: { title: string; icon?: ReactNode; className: string; runs: WorkflowRun[] }) {
  return (
    <section className="flex flex-col gap-2">
      <h2 className={clsx("flex items-center gap-1.5 self-start rounded px-1 text-[11px] font-semibold tracking-wide uppercase", className)}>
        {icon} {title}
      </h2>
      <div className="flex flex-col divide-y divide-line rounded-lg border border-line">
        {runs.map((run) => (
          <RunRow key={run.id} run={run} />
        ))}
      </div>
    </section>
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

/** A workflow run's steps, with its chats and the OK, stop and dismiss actions. */
export function RunSteps({ run, className }: { run: WorkflowRun; className?: string }) {
  const qc = useQueryClient();
  const { data: experts = [] } = useExperts();
  const agentName = useAgentNameOf();
  const openStep = useOpenStep();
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
    <div className={clsx("flex flex-col gap-1", className)}>
      {run.steps.map((s, i) => {
        const plan = stepOf(run.plan.steps, s);
        return (
          <div key={i} className="flex min-h-7 items-center gap-2 text-[12px]">
            <span className="min-w-0 flex-1 truncate">
              <span className="font-medium">
                {stepNumber(s.step, run.plan.steps[s.step]?.kind === "parallel" ? s.branch : null)}. {plan ? stepTitle(plan, experts, agentName) : "Removed step"}
              </span>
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
        {run.status === "failed" && !run.seen && (
          <Button small variant="ghost" onClick={() => act(() => api.dismissWorkflowRun(run.id))}>
            <X size={12} /> Dismiss
          </Button>
        )}
      </div>
    </div>
  );
}
