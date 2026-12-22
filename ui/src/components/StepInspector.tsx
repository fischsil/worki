import { ArrowDown, ArrowUp, Trash2 } from "lucide-react";

import { type Expert, type OnFailure, promptStep, type WorkflowSpec, type WorkflowStep } from "../lib/api";
import { useAgentSettings } from "../lib/queries";
import { AgentChips } from "./AgentChips";
import { useExpertLine } from "./ExpertsView";
import { Button, Field, Input, Select, Textarea } from "./ui";

/** A step that goes back to a step that is no longer earlier stops instead. */
export function fixLoops(steps: WorkflowStep[]): WorkflowStep[] {
  return steps.map((s, i) =>
    s.kind !== "waitForMe" && s.onFailure.kind === "backTo" && s.onFailure.step > i ? { ...s, onFailure: { kind: "stop" } } : s,
  );
}

/** Removing step `removed` (0-based) moves later loops' targets up by one. */
export function withoutStep(steps: WorkflowStep[], removed: number): WorkflowStep[] {
  const rest = steps
    .filter((_, i) => i !== removed)
    .map((s): WorkflowStep => {
      if (s.kind === "waitForMe" || s.onFailure.kind !== "backTo") return s;
      const target = s.onFailure.step - 1;
      if (target === removed) return { ...s, onFailure: { kind: "stop" } };
      return target > removed ? { ...s, onFailure: { ...s.onFailure, step: s.onFailure.step - 1 } } : s;
    });
  return fixLoops(rest);
}

export function StepInspector({
  spec,
  index,
  experts,
  onChange,
}: {
  spec: WorkflowSpec;
  index: number;
  experts: Expert[];
  onChange: (spec: WorkflowSpec) => void;
}) {
  const line = useExpertLine();
  const { data: agents } = useAgentSettings();
  const step = spec.steps[index];
  if (index < 0 || !step)
    return (
      <div className="flex flex-col gap-3">
        <h2 className="font-semibold">Workflow</h2>
        <Field label="Name">
          <Input value={spec.name} placeholder="Name this workflow" onChange={(e) => onChange({ ...spec, name: e.target.value })} />
        </Field>
        <p className="text-xs text-muted">Click a step to change it, or a + to add one.</p>
      </div>
    );

  const set = (next: WorkflowStep) => onChange({ ...spec, steps: spec.steps.map((s, i) => (i === index ? next : s)) });
  const move = (by: number) => {
    const steps = [...spec.steps];
    [steps[index], steps[index + by]] = [steps[index + by], steps[index]];
    onChange({ ...spec, steps: fixLoops(steps) });
  };
  const who = step.kind === "expert" ? `e:${step.expert}` : step.kind;
  const pick = (value: string) => {
    const onFailure = step.kind === "waitForMe" ? ({ kind: "stop" } as OnFailure) : step.onFailure;
    if (value === "waitForMe") set({ kind: "waitForMe" });
    else if (value === "prompt") set(promptStep(agents?.defaultProfile ?? "claude", onFailure));
    else set({ kind: "expert", expert: value.slice(2), input: step.kind === "expert" ? step.input : "", onFailure });
  };
  const expert = step.kind === "expert" ? experts.find((e) => e.id === step.expert) : undefined;

  return (
    <div className="flex flex-col gap-3">
      <h2 className="font-semibold">Step {index + 1}</h2>
      <Field label="Who does it">
        <Select value={who} onChange={(e) => pick(e.target.value)}>
          <optgroup label="An expert">
            {experts.map((e) => (
              <option key={e.id} value={`e:${e.id}`}>
                {e.name}
              </option>
            ))}
            {step.kind === "expert" && !expert && <option value={who}>{step.expert} (missing)</option>}
          </optgroup>
          <option value="prompt">An agent with a prompt</option>
          <option value="waitForMe">Wait for my OK</option>
        </Select>
      </Field>
      {step.kind === "expert" && (
        <>
          {expert && (
            <p className="rounded-md border border-line bg-elevated px-2.5 py-2 text-xs text-muted">
              {expert.description}
              <span className="mt-1 block font-mono text-[11px] text-faint">{line(expert)}</span>
            </p>
          )}
          <Field label="Input" hint="Extra text for this step. It also gets the previous step's final message.">
            <Textarea rows={3} value={step.input} onChange={(e) => set({ ...step, input: e.target.value })} />
          </Field>
        </>
      )}
      {step.kind === "prompt" && (
        <>
          <div className="leading-9">
            <AgentChips value={step} onChange={(v) => set({ ...step, ...v })} />
          </div>
          <Field label="Prompt">
            <Textarea rows={5} value={step.prompt} onChange={(e) => set({ ...step, prompt: e.target.value })} />
          </Field>
        </>
      )}
      {step.kind === "waitForMe" && (
        <p className="text-xs text-muted">The run waits under "Needs you" until you continue or stop it.</p>
      )}
      {step.kind !== "waitForMe" && <FailureField step={step} index={index} onChange={(onFailure) => set({ ...step, onFailure })} />}
      <div className="flex gap-1.5">
        <Button small disabled={index === 0} onClick={() => move(-1)}>
          <ArrowUp size={12} /> Up
        </Button>
        <Button small disabled={index === spec.steps.length - 1} onClick={() => move(1)}>
          <ArrowDown size={12} /> Down
        </Button>
        <Button small variant="ghost" className="ml-auto text-removed" onClick={() => onChange({ ...spec, steps: withoutStep(spec.steps, index) })}>
          <Trash2 size={12} /> Remove
        </Button>
      </div>
    </div>
  );
}

function FailureField({
  step,
  index,
  onChange,
}: {
  step: Exclude<WorkflowStep, { kind: "waitForMe" }>;
  index: number;
  onChange: (f: OnFailure) => void;
}) {
  const f = step.onFailure;
  const value = f.kind === "backTo" ? `back:${f.step}` : f.kind;
  const choose = (v: string) =>
    onChange(v.startsWith("back:") ? { kind: "backTo", step: Number(v.slice(5)), max: f.kind === "backTo" ? f.max : 3 } : { kind: v as "stop" | "continue" });
  return (
    <Field label="If it fails">
      <Select value={value} onChange={(e) => choose(e.target.value)}>
        <option value="stop">Stop and tell me</option>
        <option value="continue">Continue with the next step</option>
        {Array.from({ length: index }, (_, k) => (
          <option key={k} value={`back:${k + 1}`}>
            Go back to step {k + 1}
          </option>
        ))}
      </Select>
      {f.kind === "backTo" && (
        <span className="flex items-center gap-2 text-xs text-muted">
          At most
          <Input
            type="number"
            min={1}
            className="h-7 w-16"
            value={f.max}
            onChange={(e) => onChange({ ...f, max: Math.max(1, Number(e.target.value) || 1) })}
          />
          times
        </span>
      )}
    </Field>
  );
}
