import type { RunStatus } from "./jobTypes";

export interface ExpertSpec {
  name: string;
  description: string;
  /** An agent profile id. */
  agent: string;
  model: string;
  effort: string;
  instructions: string;
}

export interface Expert extends ExpertSpec {
  /** The folder name; it never changes, so renaming keeps every reference. */
  id: string;
  source: string;
  hash: string;
}

/** `step` is 1-based and earlier than the failing step. */
export type OnFailure = { kind: "stop" } | { kind: "continue" } | { kind: "backTo"; step: number; max: number };

/** A step an agent does. */
export type TaskStep =
  | { kind: "expert"; expert: string; input: string; onFailure: OnFailure }
  | { kind: "prompt"; prompt: string; agent: string; model: string; effort: string; onFailure: OnFailure };

/** A parallel step's steps run at the same time in the worktree; at most one edits files. Its
 * steps always have `onFailure: stop`: the parallel step's own `onFailure` applies. */
export type WorkflowStep = TaskStep | { kind: "waitForMe" } | { kind: "parallel"; steps: TaskStep[]; onFailure: OnFailure };

export interface WorkflowSpec {
  name: string;
  steps: WorkflowStep[];
}

export interface Workflow extends WorkflowSpec {
  /** The file name; it never changes, so jobs keep finding the workflow. */
  id: string;
  source: string;
  hash: string;
}

/** A new prompt step for `agent`, stopping the run when it fails. */
export const promptStep = (agent: string, onFailure: OnFailure = { kind: "stop" }): TaskStep => ({
  kind: "prompt",
  prompt: "",
  agent,
  model: "",
  effort: "medium",
  onFailure,
});


export interface StepRun {
  /** 0-based, in the run's plan. */
  step: number;
  /** 0-based, in a parallel step; 0 for other steps. */
  branch: number;
  attempt: number;
  sessionId: string | null;
  profileId: string | null;
  expertHash: string | null;
  status: RunStatus;
  message: string | null;
  startedAt: number;
  finishedAt: number | null;
}

export interface WorkflowRun {
  id: string;
  projectId: string;
  jobRunId: string | null;
  worktreePath: string;
  /** The workflow as it was when the run started. */
  plan: { workflowId: string; name: string; source: string; hash: string; steps: WorkflowStep[]; input: string };
  status: RunStatus;
  message: string | null;
  steps: StepRun[];
  startedAt: number;
  finishedAt: number | null;
  seen: boolean;
}

/** The step a step run ran: a parallel step's branch, or the step itself. */
export function stepOf(plan: WorkflowStep[], ran: StepRun): WorkflowStep | undefined {
  const step = plan[ran.step];
  return step?.kind === "parallel" ? step.steps[ran.branch] : step;
}

/** What step `index` (0-based) gets from the steps before it, such as "final messages of steps 1, 2". */
export function handoff(steps: WorkflowStep[], index: number): string | null {
  if (!steps[index] || steps[index].kind === "waitForMe") return null;
  const from = steps.slice(0, index).flatMap((s, i) => (s.kind === "waitForMe" ? [] : [i]));
  if (!from.length) return null;
  const several = from.length > 1;
  const messages = several || steps[from[0]].kind === "parallel" ? "messages" : "message";
  return `final ${messages} of step${several ? "s" : ""} ${from.map((i) => i + 1).join(", ")}`;
}

/** "3", or "3b" for a parallel step's second step; `step` is 0-based. */
export const stepNumber = (step: number, branch: number | null = null) => `${step + 1}${branch == null ? "" : String.fromCharCode(97 + branch)}`;
