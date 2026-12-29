import type { Expert, ExpertSpec, OnFailure, TaskStep, Workflow, WorkflowSpec, WorkflowStep } from "../lib/workflowTypes";
import { slug } from "../lib/text";

const expert = (id: string, agent: string, model: string, effort: string, description: string): Expert => ({
  id,
  name: id,
  description,
  agent,
  model,
  effort,
  instructions: `# ${id}\n\n${description}`,
  source: "personal",
  hash: id,
});

let experts: Expert[] = [
  expert("planner", "claude", "opus", "high", "Reads the ticket and the code, and writes a plan with steps and risks."),
  expert("plan-reviewer", "agy", "gemini-3-pro", "high", "Checks the plan against the ticket and the code, and fails with a list of changes."),
  expert("implementer", "claude", "opus", "high", "Follows the plan in small commits and fixes what the review reports."),
  expert("code-reviewer", "codex", "gpt-5", "high", "Reviews the branch against the plan and the ADRs, and fails with a list of changes."),
  expert("test-writer", "grok", "grok-4", "medium", "Adds tests for each new behaviour and runs the checks."),
  expert("pr-author", "claude", "sonnet", "low", "Pushes the branch and opens a pull request that links the ticket."),
];

const back = (step: number, max: number): OnFailure => ({ kind: "backTo", step, max });
const stop: OnFailure = { kind: "stop" };
const by = (id: string, onFailure: OnFailure = stop, input = ""): WorkflowStep => ({ kind: "expert", expert: id, input, onFailure });

let workflows: Workflow[] = [
  { id: "ship-ticket", name: "Ship a ticket", source: "personal", hash: "a",
    steps: [
      by("planner", stop, "Take the oldest open ticket."),
      by("plan-reviewer", back(1, 3), "Agree only when no necessary change remains."),
      by("implementer"),
      { kind: "parallel", steps: [by("code-reviewer") as TaskStep, by("test-writer") as TaskStep], onFailure: back(3, 3) },
      { kind: "waitForMe" },
      by("pr-author"),
    ] },
  { id: "fix-flaky-tests", name: "Fix flaky tests", source: "personal", hash: "b",
    steps: [{ kind: "prompt", prompt: "Find the flakiest test in CI.", agent: "claude", model: "sonnet", effort: "medium", onFailure: stop }, by("implementer"), by("test-writer", back(2, 2))] },
];

function newId(name: string, taken: string[]) {
  const base = slug(name) || "new";
  let id = base;
  for (let n = 2; taken.includes(id); n++) id = `${base}-${n}`;
  return id;
}

function skill(e: ExpertSpec) {
  return `---\nversion: 1\nname: ${e.name}\ndescription: ${e.description}\nagent: ${e.agent}\nmodel: ${e.model}\neffort: ${e.effort}\n---\n\n${e.instructions}\n`;
}

function fromSkill(text: string): ExpertSpec {
  const [, front = "", body = ""] = text.split(/^---$/m);
  const field = (k: string) => front.match(new RegExp(`^${k}:\\s*(.*)$`, "m"))?.[1].trim() ?? "";
  return { name: field("name"), description: field("description"), agent: field("agent"), model: field("model"), effort: field("effort"), instructions: body.trim() };
}

function taskYaml(s: TaskStep, indent: string) {
  if (s.kind === "expert") return [`${indent}- expert: ${s.expert}`, ...(s.input ? [`${indent}  input: ${s.input}`] : [])];
  return [`${indent}- prompt: ${s.prompt}`, `${indent}  agent: ${s.agent}`, `${indent}  model: ${s.model}`, `${indent}  effort: ${s.effort}`];
}

function yaml(spec: WorkflowSpec) {
  const lines = ["version: 1", `name: ${spec.name}`, "steps:"];
  for (const s of spec.steps) {
    if (s.kind === "waitForMe") lines.push("- wait_for: me");
    else if (s.kind === "parallel") lines.push("- parallel:", ...s.steps.flatMap((b) => taskYaml(b, "  ")));
    else lines.push(...taskYaml(s, ""));
    if (s.kind !== "waitForMe" && s.onFailure.kind === "continue") lines.push("  on_failure: continue");
    if (s.kind !== "waitForMe" && s.onFailure.kind === "backTo")
      lines.push("  on_failure:", `    back_to_step: ${s.onFailure.step}`, `    max: ${s.onFailure.max}`);
  }
  return lines.join("\n") + "\n";
}

const fieldOf = (chunk: string, k: string) => chunk.match(new RegExp(`^\\s*${k}:\\s*(.+)$`, "m"))?.[1].trim();

/** Reads what [`yaml`] writes; enough for the demo's editor. */
function fromYaml(text: string): WorkflowSpec {
  const name = text.match(/^name:\s*(.+)$/m)?.[1].trim() ?? "";
  const task = (chunk: string, onFailure: OnFailure): TaskStep => {
    const field = (k: string) => fieldOf(chunk, k);
    const id = field("expert");
    if (id) return { kind: "expert", expert: id, input: field("input") ?? "", onFailure };
    const prompt = field("prompt");
    if (!prompt) throw new Error("use one of expert, prompt, parallel or wait_for: me");
    return { kind: "prompt", prompt, agent: field("agent") ?? "", model: field("model") ?? "", effort: field("effort") ?? "", onFailure };
  };
  const steps = text.split(/^- /m).slice(1).map((chunk): WorkflowStep => {
    const field = (k: string) => fieldOf(chunk, k);
    const backTo = Number(field("back_to_step"));
    const onFailure: OnFailure = backTo ? back(backTo, Number(field("max") ?? 1)) : field("on_failure") === "continue" ? { kind: "continue" } : stop;
    if (field("wait_for") === "me") return { kind: "waitForMe" };
    if (chunk.startsWith("parallel:"))
      return { kind: "parallel", steps: chunk.split(/^\s+- /m).slice(1).map((b) => task(b, stop)), onFailure };
    return task(chunk, onFailure);
  });
  if (!name) throw new Error("give the workflow a name");
  return { name, steps };
}

const minutesAgo = (m: number) => Math.floor(Date.now() / 1000) - m * 60;
const RAN_BY = [["claude"], ["agy"], ["claude"], ["codex", "grok"], [null], ["claude"]];
const stepRun = (step: number, status: string, message: string | null, { sessionId = null as string | null, attempt = 1, branch = 0 } = {}) => ({
  step, branch, attempt, sessionId, profileId: RAN_BY[step][branch], expertHash: null, status, message,
  startedAt: minutesAgo(40 - step * 5), finishedAt: status === "running" || status === "waiting" ? null : minutesAgo(36 - step * 5),
});

let runs: any[] = [
  { id: "run-1", projectId: "acme-web", jobRunId: null, worktreePath: "/Users/dev/acme-web/fix/login-race",
    plan: { workflowId: "ship-ticket", name: "Ship a ticket", source: "personal", hash: "a", steps: workflows[0].steps, input: "ACME-142" },
    status: "waiting", message: "Waits for your OK",
    steps: [
      stepRun(0, "done", "Plan written"),
      stepRun(1, "failed", "The plan misses the retry after a timeout", { sessionId: "s-rev" }),
      stepRun(0, "done", "Added the retry", { attempt: 2 }),
      stepRun(1, "done", "Agrees with the plan", { attempt: 2 }),
      stepRun(2, "done", "3 commits"),
      stepRun(3, "done", "No changes needed"),
      stepRun(3, "done", "Added 6 tests", { branch: 1 }),
      stepRun(4, "waiting", "Waits for your OK"),
    ],
    startedAt: minutesAgo(40), finishedAt: null, seen: false },
];

export function handleWorkflows(cmd: string, args: Record<string, any>): unknown {
  switch (cmd) {
    case "draft_expert":
      return skill({ name: "Security reviewer", description: "Reviews a change for security problems and reports them.", agent: "claude", model: "opus", effort: "high", instructions: "Read the diff against the base branch. Report each security problem with its file and line. Change nothing." });
    case "draft_workflow": {
      const spec = args.current ?? workflows[0];
      return { name: spec.name, steps: [...spec.steps, by("test-writer")] };
    }
    case "list_workflow_runs":
      return runs;
    case "job_workflow_run":
      return args.jobRunId === "w1" ? { ...runs[0], jobRunId: "w1" } : null;
    case "run_workflow": {
      const workflow = workflows.find((w) => w.id === args.workflowId)!;
      const run = { id: `run-${Date.now()}`, projectId: args.projectId, jobRunId: null, worktreePath: args.worktreePath,
        plan: { workflowId: workflow.id, name: workflow.name, source: "personal", hash: workflow.hash, steps: workflow.steps, input: args.input },
        status: "running", message: null, steps: [stepRun(0, "running", null)], startedAt: minutesAgo(0), finishedAt: null, seen: false };
      runs = [run, ...runs];
      return run;
    }
    case "approve_workflow_run": {
      const run = runs.find((r) => r.id === args.id);
      Object.assign(run.steps.at(-1), { status: "done", message: "You said OK" });
      run.steps.push(stepRun(4, "running", null));
      return Object.assign(run, { status: "running", message: null, seen: true });
    }
    case "stop_workflow_run":
      return Object.assign(runs.find((r) => r.id === args.id), { status: "failed", message: "You stopped the run", seen: true });
    case "dismiss_workflow_run":
      return Object.assign(runs.find((r) => r.id === args.id), { seen: true });
    case "list_experts":
      return experts;
    case "expert_text":
      return skill(experts.find((e) => e.id === args.id) ?? experts[0]);
    case "save_expert":
    case "save_expert_text": {
      const spec: ExpertSpec = cmd === "save_expert" ? args.spec : fromSkill(args.text);
      const id = args.id ?? newId(spec.name, experts.map((e) => e.id));
      const saved: Expert = { ...spec, id, source: "personal", hash: String(Date.now()) };
      experts = args.id ? experts.map((e) => (e.id === id ? saved : e)) : [...experts, saved];
      return saved;
    }
    case "delete_expert": {
      const users = workflows.filter((w) => w.steps.some((s) => s.kind === "expert" && s.expert === args.id));
      if (users.length) throw new Error(`${users.map((w) => w.name).join(", ")} uses this expert; change those steps first`);
      experts = experts.filter((e) => e.id !== args.id);
      return null;
    }
    case "list_workflows":
      return workflows;
    case "save_workflow": {
      const id = args.id ?? newId(args.spec.name, workflows.map((w) => w.id));
      const saved: Workflow = { ...args.spec, id, source: "personal", hash: String(Date.now()) };
      workflows = args.id ? workflows.map((w) => (w.id === id ? saved : w)) : [...workflows, saved];
      return saved;
    }
    case "delete_workflow":
      workflows = workflows.filter((w) => w.id !== args.id);
      return null;
    case "workflow_yaml":
      return yaml(args.spec);
    case "parse_workflow_yaml":
      return fromYaml(args.text);
    default:
      return undefined;
  }
}
