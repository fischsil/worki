import clsx from "clsx";
import { type ReactNode, useId, useLayoutEffect, useMemo, useRef, useState } from "react";
import { Columns2, Hand, MessageSquare, Plus, RotateCcw, UserRound } from "lucide-react";

import { type Expert, handoff, stepNumber, type TaskStep, type WorkflowStep } from "../lib/api";
import { layoutLoops, type Loop } from "../lib/loops";
import { useAgentCommand, useAgentNameOf } from "../lib/queries";
import { AgentIcon } from "./AgentIcon";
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

export function StepAgentIcon({ agent }: { agent: string | null }) {
  const command = useAgentCommand(agent);
  return command ? <AgentIcon command={command} size={14} /> : null;
}

function FailureNote({ step }: { step: WorkflowStep }) {
  if (step.kind === "waitForMe" || step.onFailure.kind !== "continue") return null;
  return <span className="mt-1 flex items-center gap-1 text-[11px] text-muted">↓ continues on failure</span>;
}

function HandoffNote({ text }: { text: string | null }) {
  return text && <span className="text-[11px] text-muted">↓ {text}</span>;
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
  const loops = useMemo(() => layoutLoops(steps), [steps]);
  return (
    <div className="relative flex min-w-max flex-col items-center gap-1 py-4" style={loopRoom(loops)}>
      <LoopArrows steps={steps} loops={loops} />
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
            <div data-step={i} className={clsx("flex flex-col gap-2 rounded-xl border border-dashed p-2", is(i) ? "border-accent ring-1 ring-accent" : "border-line")}>
              <button onClick={() => onSelect({ step: i, branch: null })} className="px-1 text-left">
                <span className="flex items-center gap-1.5 text-[10px] font-semibold tracking-wide text-faint">
                  <Columns2 size={10} /> STEP {i + 1} · IN PARALLEL
                  <LoopBadge step={step} />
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
            <StepCard step={step} index={i} label={`STEP ${i + 1}`} experts={experts} selected={is(i)} onClick={() => onSelect({ step: i, branch: null })} />
          )}
          <AddButton label={`Add a step at ${i + 2}`} kinds={STEP_KINDS} onAdd={(kind) => onAdd(i + 1, kind)} />
          <HandoffNote text={handoff(steps, i + 1)} />
        </div>
      ))}
    </div>
  );
}

function StepCard({
  step,
  index,
  label,
  experts,
  selected,
  onClick,
  className = "w-64",
}: {
  step: Exclude<WorkflowStep, { kind: "parallel" }>;
  index?: number;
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
      data-step={index}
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
        <LoopBadge step={step} />
      </span>
      <span className="flex items-center gap-1.5 font-semibold">
        <StepAgentIcon agent={step.kind === "prompt" ? step.agent : (expert?.agent ?? null)} />
        <span className="truncate">{stepTitle(step, experts, agentName)}</span>
      </span>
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

const LANE = 30;
const CORNER = 6;
const LABEL_WIDTH = 210;

const lanes = (loops: Loop[], side: Loop["side"]) => Math.max(0, ...loops.filter((l) => l.side === side).map((l) => l.lane + 1));

/** Room beside the steps for the loops' lanes, and on the right for their labels. */
function loopRoom(loops: Loop[]) {
  if (!loops.length) return { paddingLeft: 64, paddingRight: 64 };
  return { paddingLeft: 32 + lanes(loops, "left") * LANE, paddingRight: 36 + lanes(loops, "right") * LANE + LABEL_WIDTH };
}

/** A dashed arrow from each step that goes back on failure to the step it goes back to. */
function LoopArrows({ steps, loops }: { steps: WorkflowStep[]; loops: Loop[] }) {
  const svg = useRef<SVGSVGElement>(null);
  const head = `loop${useId().replace(/\W/g, "")}`;
  const [drawn, setDrawn] = useState<{ d: string; label: string; labelAt: [number, number] }[]>([]);
  useLayoutEffect(() => {
    const el = svg.current?.parentElement;
    if (!el) return;
    const draw = () => {
      const box = el.getBoundingClientRect();
      const at = (i: number) => el.querySelector(`[data-step="${i}"]`)?.getBoundingClientRect();
      const cards = steps.flatMap((_, i) => at(i) ?? []);
      const right = Math.max(...cards.map((c) => c.right)) - box.left + 20;
      const left = Math.min(...cards.map((c) => c.left)) - box.left - 20;
      const labelX = right + lanes(loops, "right") * LANE + 16;
      setDrawn(
        loops.flatMap((loop) => {
          const a = at(loop.from);
          const b = at(loop.to);
          if (!a || !b) return [];
          const dir = loop.side === "right" ? 1 : -1;
          const x = loop.side === "right" ? right + loop.lane * LANE : left - loop.lane * LANE;
          const edge = (r: DOMRect) => (loop.side === "right" ? r.right : r.left) - box.left;
          const ay = a.top + a.height * 0.3 - box.top;
          const by = b.top + b.height * 0.55 + loop.arrival * 10 - box.top;
          const d = `M ${edge(a)} ${ay} H ${x - dir * CORNER} Q ${x} ${ay} ${x} ${ay - CORNER} V ${by + CORNER} Q ${x} ${by} ${x - dir * CORNER} ${by} H ${edge(b) + dir * 4}`;
          return [{ d, label: `↺ step ${loop.from + 1} fails → back to ${loop.to + 1} · max ${loop.max}`, labelAt: [labelX, ay] }];
        }),
      );
    };
    draw();
    const observer = new ResizeObserver(draw);
    observer.observe(el);
    return () => observer.disconnect();
  }, [steps, loops]);
  return (
    <svg ref={svg} className="pointer-events-none absolute inset-0 size-full overflow-visible text-removed" aria-hidden>
      <defs>
        <marker id={head} viewBox="0 0 8 8" refX="7" refY="4" markerWidth="8" markerHeight="8" orient="auto">
          <path d="M0,0 L8,4 L0,8 z" fill="currentColor" />
        </marker>
      </defs>
      {drawn.map(({ d, label, labelAt: [x, y] }) => (
        <g key={d}>
          <path d={d} fill="none" stroke="currentColor" strokeWidth={1.5} strokeDasharray="5 4" markerEnd={`url(#${head})`} />
          <text x={x} y={y} dominantBaseline="middle" fill="currentColor" className="text-[12px]">
            {label}
          </text>
        </g>
      ))}
    </svg>
  );
}

function LoopBadge({ step }: { step: WorkflowStep }) {
  if (step.kind === "waitForMe" || step.onFailure.kind !== "backTo") return null;
  return (
    <span className="ml-auto flex items-center gap-0.5 rounded bg-removed/15 px-1.5 py-0.5 text-[10px] font-medium text-removed">
      <RotateCcw size={10} /> {step.onFailure.max}×
    </span>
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
