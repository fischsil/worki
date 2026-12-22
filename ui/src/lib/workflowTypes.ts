export type ExpertPermission = "edit files" | "read only";

export interface ExpertSpec {
  name: string;
  description: string;
  /** An agent profile id. */
  agent: string;
  model: string;
  effort: string;
  permission: ExpertPermission;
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

export type WorkflowStep =
  | { kind: "expert"; expert: string; input: string; onFailure: OnFailure }
  | { kind: "prompt"; prompt: string; agent: string; model: string; effort: string; onFailure: OnFailure }
  | { kind: "waitForMe" };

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
