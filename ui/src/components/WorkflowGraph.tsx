import clsx from "clsx";
import { CornerUpLeft, Hand, MessageSquare, Plus, UserRound } from "lucide-react";

import type { Expert, WorkflowStep } from "../lib/api";
import { useAgentSettings } from "../lib/queries";
import { useExpertLine } from "./ExpertsView";
import { Menu } from "./Menu";

export type NewStep = "prompt" | "expert" | "waitForMe";

export function stepTitle(step: WorkflowStep, experts: Expert[], agentName: (id: string) => string): string {
  if (step.kind === "waitForMe") return "Your OK";
  if (step.kind === "prompt") return `Prompt · ${agentName(step.agent)}`;
  return experts.find((e) => e.id === step.expert)?.name ?? step.expert;
}

export function useAgentNameOf() {
  const { data } = useAgentSettings();
  return (id: string) => data?.profiles.find((p) => p.id === id)?.name ?? id;
}

function failureNote(step: WorkflowStep): string | null {
  if (step.kind === "waitForMe") return null;
  if (step.onFailure.kind === "continue") return "↓ continues on failure";
  if (step.onFailure.kind === "backTo") return `↺ back to ${step.onFailure.step} · max ${step.onFailure.max}`;
  return null;
}

export function WorkflowGraph({
  steps,
  experts,
  selected,
  onSelect,
  onAdd,
}: {
  steps: WorkflowStep[];
  experts: Expert[];
  selected: number;
  onSelect: (i: number) => void;
  onAdd: (at: number, kind: NewStep) => void;
}) {
  const line = useExpertLine();
  const agentName = useAgentNameOf();
  return (
    <div className="flex flex-col items-center gap-1 py-4">
      <button
        onClick={() => onSelect(-1)}
        className={clsx("w-64 rounded-lg border px-3 py-2 text-left", selected === -1 ? "border-accent" : "border-line bg-elevated")}
      >
        <span className="text-[10px] font-semibold tracking-wide text-faint">START</span>
        <span className="block font-semibold">Workflow</span>
      </button>
      <AddButton at={0} onAdd={onAdd} />
      {steps.map((step, i) => {
        const expert = step.kind === "expert" ? experts.find((e) => e.id === step.expert) : undefined;
        const missing = step.kind === "expert" && !expert;
        const note = failureNote(step);
        return (
          <div key={i} className="flex flex-col items-center gap-1">
            <button
              onClick={() => onSelect(i)}
              className={clsx(
                "w-64 rounded-lg border px-3 py-2 text-left",
                step.kind === "waitForMe" ? "border-dashed border-warn/70 bg-warn/5" : "bg-elevated",
                selected === i ? "border-accent ring-1 ring-accent" : step.kind !== "waitForMe" && "border-line",
                missing && "border-removed",
              )}
            >
              <span className="flex items-center gap-1.5 text-[10px] font-semibold tracking-wide text-faint">
                {step.kind === "expert" ? <UserRound size={10} /> : step.kind === "prompt" ? <MessageSquare size={10} /> : <Hand size={10} />}
                STEP {i + 1} · {step.kind === "expert" ? "EXPERT" : step.kind === "prompt" ? "PROMPT" : "YOU"}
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
              {note && (
                <span
                  className={clsx(
                    "mt-1 flex items-center gap-1 text-[11px]",
                    step.kind !== "waitForMe" && step.onFailure.kind === "backTo" ? "text-removed" : "text-muted",
                  )}
                >
                  {step.kind !== "waitForMe" && step.onFailure.kind === "backTo" && <CornerUpLeft size={11} />}
                  {note}
                </span>
              )}
            </button>
            <AddButton at={i + 1} onAdd={onAdd} />
          </div>
        );
      })}
    </div>
  );
}

function AddButton({ at, onAdd }: { at: number; onAdd: (at: number, kind: NewStep) => void }) {
  return (
    <Menu
      trigger={(open) => (
        <button
          onClick={open}
          aria-label={`Add a step at ${at + 1}`}
          className="flex size-5 items-center justify-center rounded-full border border-line bg-panel text-muted hover:border-accent hover:text-accent"
        >
          <Plus size={11} />
        </button>
      )}
      items={[
        { label: "An agent with a prompt", icon: <MessageSquare size={13} />, onSelect: () => onAdd(at, "prompt") },
        { label: "An expert", icon: <UserRound size={13} />, onSelect: () => onAdd(at, "expert") },
        { label: "Wait for my OK", icon: <Hand size={13} />, onSelect: () => onAdd(at, "waitForMe") },
      ]}
    />
  );
}
