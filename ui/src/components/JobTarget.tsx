import { api, type Workflow } from "../lib/api";
import { useWorkflows } from "../lib/queries";
import { plural } from "../lib/text";
import { Segmented } from "./Segmented";
import { Select } from "./ui";

export type Target = "prompt" | "workflow";
export const NEW_WORKFLOW = "";

const TARGETS = [
  { value: "prompt", label: "A prompt" },
  { value: "workflow", label: "A workflow" },
] as const;

export function TargetChoice({ value, onChange }: { value: Target; onChange: (t: Target) => void }) {
  return <Segmented choices={TARGETS} value={value} onChange={onChange} />;
}

/** The workflow a job runs; "Create new…" makes one when the job is saved. */
export function WorkflowPick({ value, onChange }: { value: string; onChange: (id: string) => void }) {
  const { data: workflows = [] } = useWorkflows();
  return (
    <Select value={value} onChange={(e) => onChange(e.target.value)} aria-label="Workflow" className="h-9 w-full">
      {workflows.map((w) => (
        <option key={w.id} value={w.id}>
          {w.name} · {plural(w.steps.length, "step")}
        </option>
      ))}
      <option value={NEW_WORKFLOW}>Create new…</option>
    </Select>
  );
}

/** A workflow to fill in, for a job that picked "Create new…": it only waits for the user's OK. */
export function createWorkflowFor(jobName: string): Promise<Workflow> {
  return api.saveWorkflow(null, { name: jobName.trim() || "New workflow", steps: [{ kind: "waitForMe" }] });
}
