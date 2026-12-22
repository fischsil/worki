import { useQueryClient } from "@tanstack/react-query";
import clsx from "clsx";
import { Check, ChevronRight, MessageSquare, Square, X } from "lucide-react";
import { useState } from "react";

import { api, errorMessage, type SessionInfo, type StepRun, type WorkflowRun } from "../lib/api";
import { whenLabel } from "../lib/jobs";
import { keys, useExperts, useProjects, useWorkflowRuns } from "../lib/queries";
import { useUi } from "../lib/store";
import { toast } from "../lib/toast";
import { StatusPill } from "./jobParts";
import { stepTitle, useAgentNameOf } from "./WorkflowGraph";
import { Button } from "./ui";

export const runNeedsYou = (r: WorkflowRun) => r.status === "waiting" || (r.status === "failed" && !r.seen);

function useOpenStep() {
  const qc = useQueryClient();
  const select = useUi((s) => s.select);
  const setActive = useUi((s) => s.setActiveSession);
  return async (run: WorkflowRun, step: StepRun) => {
    if (!step.sessionId || !step.profileId) return;
    const sessions = await api.listSessions();
    const session = sessions.find((s) => s.id === step.sessionId);
    if (session?.state.kind !== "running") {
      try {
        if (session) await api.closeSession(session.id);
        const info = await api.spawnChatSession(run.projectId, run.worktreePath, step.profileId, step.sessionId);
        qc.setQueryData<SessionInfo[]>(keys.sessions, (old) => [...(old ?? []).filter((s) => s.id !== info.id), info]);
      } catch (e) {
        toast(`Couldn't reopen the step's chat: ${errorMessage(e)}`);
      }
    }
    if (!run.seen) api.dismissWorkflowRun(run.id).catch(() => {});
    select(run.projectId, run.worktreePath);
    setActive(run.worktreePath, step.sessionId);
  };
}

export function WorkflowRuns() {
  const { data: runs = [] } = useWorkflowRuns();
  if (runs.length === 0) return null;
  const sorted = [...runs].sort((a, b) => Number(runNeedsYou(b)) - Number(runNeedsYou(a)) || b.startedAt - a.startedAt);
  return (
    <section className="flex flex-col gap-2">
      <h2 className="text-[12px] font-semibold text-muted">Runs</h2>
      <div className="flex flex-col divide-y divide-line rounded-lg border border-line">
        {sorted.map((run) => (
          <RunRow key={run.id} run={run} />
        ))}
      </div>
    </section>
  );
}

function RunRow({ run }: { run: WorkflowRun }) {
  const [open, setOpen] = useState(runNeedsYou(run));
  const { data: projects = [] } = useProjects();
  const project = projects.find((p) => p.id === run.projectId);

  return (
    <div className="flex flex-col">
      <button className="grid grid-cols-[14px_104px_minmax(0,1fr)_minmax(0,1fr)_110px] items-center gap-3 px-3 py-2 text-left hover:bg-hover" onClick={() => setOpen(!open)}>
        <ChevronRight size={13} className={clsx("text-faint transition-transform", open && "rotate-90")} />
        <StatusPill run={run} />
        <span className="min-w-0">
          <span className="block truncate font-semibold">{run.plan.name}</span>
          <span className="block truncate text-[11px] text-muted">{run.message ?? ""}</span>
        </span>
        <span className="min-w-0 truncate text-[12px] text-muted">
          {project?.name ?? "Removed project"} · {run.worktreePath.split("/").pop()}
        </span>
        <span className="text-[12px] text-muted">{whenLabel(run.startedAt)}</span>
      </button>
      {open && <RunSteps run={run} className="bg-panel/40 px-3 pt-1 pb-3 pl-10" />}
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
  const waitsForOk = run.status === "waiting" && current && run.plan.steps[current.step]?.kind === "waitForMe";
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
        const plan = run.plan.steps[s.step];
        return (
          <div key={i} className="grid grid-cols-[104px_minmax(0,1fr)_auto] items-center gap-3 text-[12px]">
            <StatusPill run={s} />
            <span className="min-w-0 truncate">
              <span className="font-medium">
                {s.step + 1}. {plan ? stepTitle(plan, experts, agentName) : "Removed step"}
              </span>
              {s.attempt > 1 && <span className="text-faint"> · try {s.attempt}</span>}
              {s.message && <span className="text-muted"> · {s.message}</span>}
            </span>
            {s.sessionId ? (
              <Button small variant="ghost" onClick={() => openStep(run, s)}>
                <MessageSquare size={12} /> Open chat
              </Button>
            ) : (
              <span />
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
