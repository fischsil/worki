import type { ChatCommand } from "./sessionTypes";
import { plural } from "./text";
import type { Expert, Workflow } from "./workflowTypes";

/** `/expert:<id>` and `/workflow:<id>` for each one the user has, beside the agent's own commands. */
export function definitionCommands(experts: Expert[], workflows: Workflow[]): ChatCommand[] {
  return [
    ...experts.map((e) => ({ trigger: `/expert:${e.id}`, argumentHint: "<task>", description: `${e.name}: ${e.description}` })),
    ...workflows.map((w) => ({
      trigger: `/workflow:${w.id}`,
      argumentHint: "<input>",
      description: `${w.name}: ${plural(w.steps.length, "step")}`,
    })),
  ];
}

/** The message an `/expert:<id> task` or `/workflow:<id> input` becomes: a request to run it through
 * worki's MCP server, which every chat agent has. Null for any other text. */
export function definitionMessage(text: string, experts: Expert[], workflows: Workflow[]): string | null {
  const [, kind, id, rest = ""] = /^\/(expert|workflow):(\S+)\s*([\s\S]*)$/.exec(text) ?? [];
  const given = rest.trim();
  if (kind === "expert") {
    const expert = experts.find((e) => e.id === id);
    if (!expert) return null;
    return [
      `Run the expert \`${expert.id}\` (${expert.name}) with the \`run_expert\` tool of the worki MCP server, then tell me what it found.`,
      given ? `Its task:\n\n${given}` : "Give it the task this conversation is about, with all the context it needs.",
    ].join("\n\n");
  }
  const workflow = workflows.find((w) => w.id === id);
  if (!workflow) return null;
  return [
    `Run the workflow \`${workflow.id}\` (${workflow.name}) with the \`run_workflow\` tool of the worki MCP server, then tell me how it ended.`,
    given ? `Its input:\n\n${given}` : "If this conversation is about a task for it, give it that as the input, with all the context its steps need.",
  ].join("\n\n");
}
