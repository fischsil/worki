import type { ChatCommand } from "./sessionTypes";
import type { Expert } from "./workflowTypes";

const PREFIX = "/expert:";

/** `/expert:<id>` for each expert, beside the agent's own commands. */
export function expertCommands(experts: Expert[]): ChatCommand[] {
  return experts.map((e) => ({ trigger: `${PREFIX}${e.id}`, argumentHint: "<task>", description: `${e.name}: ${e.description}` }));
}

/** The message an `/expert:<id> task` becomes: a request to run that expert through worki's
 * `run_expert` tool, which every agent with worki's MCP server has. Null for any other text. */
export function expertMessage(text: string, experts: Expert[]): string | null {
  const [, id, task] = /^\/expert:(\S+)\s*([\s\S]*)$/.exec(text) ?? [];
  const expert = experts.find((e) => e.id === id);
  if (!expert) return null;
  return [
    `Run the expert \`${expert.id}\` (${expert.name}) with the \`run_expert\` tool of the worki MCP server, then tell me what it found.`,
    task.trim() ? `Its task:\n\n${task.trim()}` : "Give it the task this conversation is about, with all the context it needs.",
  ].join("\n\n");
}
