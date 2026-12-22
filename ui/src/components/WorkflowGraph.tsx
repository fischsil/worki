import clsx from "clsx";
import type { ReactNode } from "react";
import { Columns2, CornerUpLeft, Hand, MessageSquare, Plus, UserRound } from "lucide-react";

import { type Expert, stepNumber, type TaskStep, type WorkflowStep } from "../lib/api";
import { useAgentNameOf } from "../lib/queries";
import { useExpertLine } from "./ExpertsView";
import { Menu } from "./Menu";

export type NewStep = "prompt" | "expert" | "waitForMe" | "parallel";

/** A step, or a parallel step's step; step -1 is the workflow itself. */
export interface Selection {
  step: number;
  branch: number | null;
}

export const WHOLE_WORKFLOW: Selection = { step: -1, branch: null };

export function stepTitle(step: WorkflowStep, experts: Expert[], agentName: (id: string) => string): string {
  if (step.kind === "waitForMe") return "Your OK";
  if (step.kind === "parallel") return step.steps.map((s) => stepTitle(s, experts, agentName)).join(" + ");
  if (step.kind === "prompt") return `Prompt · ${agentName(step.agent)}`;
  return experts.find((e) => e.id === step.expert)?.name ?? step.expert;
}

function FailureNote({ step }: { step: WorkflowStep }) {
  if (step.kind === "waitForMe" || step.onFailure.kind === "stop") return null;
  const f = step.onFailure;
  return (
    <span className={clsx("mt-1 flex items-center gap-1 text-[11px]", f.kind === "backTo" ? "text-removed" : "text-muted")}>
      {f.kind === "backTo" && <CornerUpLeft size={11} />}
      {f.kind === "backTo" ? `↺ back to ${f.step} · max ${f.max}` : "↓ continues on failure"}
    </span>
  );
}

export function WorkflowGraph({
  steps,
  experts,
  selected,
  onSelect,
  onAdd,
  onAddBranch,
}: {
  steps: WorkflowStep[];
  experts: Expert[];
  selected: Selection;
  onSelect: (s: Selection) => void;
  onAdd: (at: number, kind: NewStep) => void;
  onAddBranch: (step: number, kind: TaskStep["kind"]) => void;
}) {
  const is = (step: number, branch: number | null = null) => selected.step === step && selected.branch === branch;
  return (
    <div className="flex min-w-max flex-col items-center gap-1 px-4 py-4">
      <button
        onClick={() => onSelect(WHOLE_WORKFLOW)}
        className={clsx("w-64 rounded-lg border px-3 py-2 text-left", is(-1) ? "border-accent" : "border-line bg-elevated")}
      >
        <span className="text-[10px] font-semibold tracking-wide text-faint">START</span>
        <span className="block font-semibold">Workflow</span>
      </button>
      <AddButton label="Add a step at 1" kinds={STEP_KINDS} onAdd={(kind) => onAdd(0, kind)} />
      {steps.map((step, i) => (
        <div key={i} className="flex flex-col items-center gap-1">
          {step.kind === "parallel" ? (
            <div className={clsx("flex flex-col gap-2 rounded-xl border border-dashed p-2", is(i) ? "border-accent ring-1 ring-accent" : "border-line")}>
              <button onClick={() => onSelect({ step: i, branch: null })} className="px-1 text-left">
                <span className="flex items-center gap-1.5 text-[10px] font-semibold tracking-wide text-faint">
                  <Columns2 size={10} /> STEP {i + 1} · IN PARALLEL
                </span>
                <FailureNote step={step} />
              </button>
              <div className="flex items-center gap-2">
                {step.steps.map((branch, k) => (
                  <StepCard
                    key={k}
                    step={branch}
                    label={stepNumber(i, k).toUpperCase()}
                    experts={experts}
                    selected={is(i, k)}
                    onClick={() => onSelect({ step: i, branch: k })}
                    className="w-52"
                  />
                ))}
                <AddButton label="Add a step in parallel" kinds={BRANCH_KINDS} onAdd={(kind) => onAddBranch(i, kind)} />
              </div>
            </div>
          ) : (
            <StepCard step={step} label={`STEP ${i + 1}`} experts={experts} selected={is(i)} onClick={() => onSelect({ step: i, branch: null })} />
          )}
          <AddButton label={`Add a step at ${i + 2}`} kinds={STEP_KINDS} onAdd={(kind) => onAdd(i + 1, kind)} />
        </div>
      ))}
    </div>
  );
}

function StepCard({
  step,
  label,
  experts,
  selected,
  onClick,
  className = "w-64",
}: {
  step: Exclude<WorkflowStep, { kind: "parallel" }>;
  label: string;
  experts: Expert[];
  selected: boolean;
  onClick: () => void;
  className?: string;
}) {
  const line = useExpertLine();
  const agentName = useAgentNameOf();
  const expert = step.kind === "expert" ? experts.find((e) => e.id === step.expert) : undefined;
  const missing = step.kind === "expert" && !expert;
  return (
    <button
      onClick={onClick}
      className={clsx(
        "rounded-lg border px-3 py-2 text-left",
        className,
        step.kind === "waitForMe" ? "border-dashed border-warn/70 bg-warn/5" : "bg-elevated",
        selected ? "border-accent ring-1 ring-accent" : step.kind !== "waitForMe" && "border-line",
        missing && "border-removed",
      )}
    >
      <span className="flex items-center gap-1.5 text-[10px] font-semibold tracking-wide text-faint">
        {step.kind === "expert" ? <UserRound size={10} /> : step.kind === "prompt" ? <MessageSquare size={10} /> : <Hand size={10} />}
        {label} · {step.kind === "expert" ? "EXPERT" : step.kind === "prompt" ? "PROMPT" : "YOU"}
      </span>
      <span className="block truncate font-semibold">{stepTitle(step, experts, agentName)}</span>
      <span className="block truncate text-[11px] text-muted">
        {step.kind === "waitForMe"
          ? 'Waits under "Needs you"'
          : step.kind === "prompt"
            ? `${step.model} · ${step.effort}`
            : expert
              ? line(expert)
              : "missing expert"}
      </span>
      <FailureNote step={step} />
    </button>
  );
}

const ADD: Record<NewStep, { label: string; icon: ReactNode }> = {
  prompt: { label: "An agent with a prompt", icon: <MessageSquare size={13} /> },
  expert: { label: "An expert", icon: <UserRound size={13} /> },
  parallel: { label: "Steps in parallel", icon: <Columns2 size={13} /> },
  waitForMe: { label: "Wait for my OK", icon: <Hand size={13} /> },
};

function AddButton<K extends NewStep>({ label, kinds, onAdd }: { label: string; kinds: K[]; onAdd: (kind: K) => void }) {
  return (
    <Menu
      trigger={(open) => (
        <button
          onClick={open}
          aria-label={label}
          title={label}
          className="flex size-5 shrink-0 items-center justify-center rounded-full border border-line bg-panel text-muted hover:border-accent hover:text-accent"
        >
          <Plus size={11} />
        </button>
      )}
      items={kinds.map((kind) => ({ ...ADD[kind], onSelect: () => onAdd(kind) }))}
    />
  );
}

const STEP_KINDS: NewStep[] = ["prompt", "expert", "parallel", "waitForMe"];
const BRANCH_KINDS: TaskStep["kind"][] = ["prompt", "expert"];
