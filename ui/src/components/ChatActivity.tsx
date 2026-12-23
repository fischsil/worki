import { Bouncy, ChaoticOrbit, DotPulse, DotStream, DotWave, Helix, Mirage, Orbit, Ping, Pulsar, Quantum, Ripples, Squircle, TailChase, Tailspin, Trio, Waveform } from "ldrs/react";
import "ldrs/react/Bouncy.css";
import "ldrs/react/ChaoticOrbit.css";
import "ldrs/react/DotPulse.css";
import "ldrs/react/DotStream.css";
import "ldrs/react/DotWave.css";
import "ldrs/react/Helix.css";
import "ldrs/react/Mirage.css";
import "ldrs/react/Orbit.css";
import "ldrs/react/Ping.css";
import "ldrs/react/Pulsar.css";
import "ldrs/react/Quantum.css";
import "ldrs/react/Ripples.css";
import "ldrs/react/Squircle.css";
import "ldrs/react/TailChase.css";
import "ldrs/react/Tailspin.css";
import "ldrs/react/Trio.css";
import "ldrs/react/Waveform.css";
import clsx from "clsx";
import { Bot, ChevronRight, LoaderCircle, SquareTerminal, X } from "lucide-react";
import { type ReactNode, useState } from "react";

import { type AgentProfile, type AgentStatusKind } from "../lib/api";
import { type Chat, type ChatItem } from "../lib/chat";
import { useAgentSettings } from "../lib/queries";
import { elapsed, useNow } from "../lib/time";
import { AgentIcon } from "./AgentIcon";
import { type Tool } from "./ChatView";
import { summary } from "./ChatTools";

/** The tool call that's running, followed by what its subagent is running, if any. */
function runningTools(items: ChatItem[]): Tool[] {
  for (let i = items.length - 1; i >= 0; i--) {
    const item = items[i];
    if (item.kind === "tool" && !item.result) return [item, ...runningTools(item.children)];
  }
  return [];
}

const STATUS_LABELS: Partial<Record<AgentStatusKind, string>> = {
  requesting: "Waiting for the model",
  thinking: "Thinking",
  writing: "Writing",
  compacting: "Compacting the conversation",
};

function activityLabel(chat: Chat, tools: Tool[], root: string): string {
  if (tools.length > 0)
    return tools.map((t) => [t.name, summary(t.name, t.input, root)].filter(Boolean).join(" ")).join(" › ");
  const status = chat.status;
  if (!status) return "Working";
  if (status.status === "tool") return status.tool ? `Preparing ${status.tool}` : "Preparing a tool call";
  return STATUS_LABELS[status.status] ?? status.status.charAt(0).toUpperCase() + status.status.slice(1);
}

/** A `run_agent` call of worki's MCP server: another agent working on a task for this one. */
interface Delegation {
  command: string;
  name: string;
  task: string;
  /** The project and worktree, when it isn't this one's. */
  where: string | null;
}

export const RUN_AGENT_TOOLS = new Set(["mcp__worki__run_agent", "worki.run_agent", "mcp_worki_run_agent"]);

function delegation(tool: Tool, profiles: AgentProfile[] | undefined): Delegation | null {
  if (!RUN_AGENT_TOOLS.has(tool.name)) return null;
  const str = (key: string) => (typeof tool.input[key] === "string" ? (tool.input[key] as string) : "");
  const profile = profiles?.find((p) => p.id === str("agent"));
  const where = [str("project"), str("worktree")].filter(Boolean).join("/");
  return {
    command: profile?.command ?? str("agent"),
    name: profile?.name ?? str("agent"),
    task: str("task"),
    where: str("project") ? where : null,
  };
}

export function useDelegation(tool: Tool | undefined): Delegation | null {
  const profiles = useAgentSettings().data?.profiles;
  return tool ? delegation(tool, profiles) : null;
}

export function Activity({ chat, root }: { chat: Chat; root: string }) {
  const now = useNow(true);
  const tools = runningTools(chat.items);
  const running = tools.at(-1);
  const delegated = useDelegation(running);
  return (
    <div className="flex min-w-0 items-center gap-2 fs-chat-xs text-muted">
      {delegated ? <AgentIcon command={delegated.command} /> : <Spinner seed={chat.turnStarted ?? 0} />}
      <span className="shimmer min-w-0 truncate">
        {delegated ? `${delegated.name}: ${running?.progress ?? delegated.task}` : activityLabel(chat, tools, root)}…
      </span>
      {chat.turnStarted && <span className="shrink-0 text-faint tabular-nums">{elapsed(chat.turnStarted, now)}</span>}
    </div>
  );
}

const SPINNERS: ReactNode[] = [
  <DotPulse size="22" color="var(--accent)" />,
  <DotWave size="22" color="var(--accent)" />,
  <DotStream size="22" color="var(--accent)" />,
  <Bouncy size="22" color="var(--accent)" />,
  <ChaoticOrbit size="14" color="var(--accent)" />,
  <Orbit size="14" color="var(--accent)" />,
  <Ping size="14" color="var(--accent)" />,
  <Quantum size="14" color="var(--accent)" />,
  <Ripples size="14" color="var(--accent)" />,
  <Pulsar size="14" color="var(--accent)" />,
  <Helix size="14" color="var(--accent)" />,
  <Trio size="14" color="var(--accent)" />,
  <Mirage size="22" color="var(--accent)" />,
  <TailChase size="14" color="var(--accent)" />,
  <Waveform size="14" stroke="2" color="var(--accent)" />,
  <Tailspin size="14" stroke="2" color="var(--accent)" />,
  <Squircle size="14" stroke="2" color="var(--accent)" />,
];

function Spinner({ seed }: { seed: number }) {
  return (
    <span aria-hidden className="chat-spinner flex h-4 shrink-0 items-center">
      {SPINNERS[seed % SPINNERS.length]}
    </span>
  );
}

export function BackgroundJobs({ tasks, onStop }: { tasks: Chat["background"]; onStop: (ids: string[]) => void }) {
  const [open, setOpen] = useState(true);
  const now = useNow(open);
  return (
    <div className="flex flex-col">
      <button
        onClick={() => setOpen((o) => !o)}
        className="flex w-fit items-center gap-1.5 rounded px-1 py-0.5 fs-chat-xs text-muted hover:bg-hover hover:text-fg"
      >
        <ChevronRight size={12} className={clsx("shrink-0 transition-transform", open && "rotate-90")} />
        <LoaderCircle size={11} className="shrink-0 animate-spin" />
        {tasks.length === 1 ? "1 background job" : `${tasks.length} background jobs`}
      </button>
      {open && (
        <ul className="ml-4 flex flex-col gap-0.5 border-l border-line py-0.5 pl-3">
          {tasks.map((t) => (
            <li key={t.id} className="flex min-w-0 items-center gap-2 fs-chat-xs">
              {t.kind.includes("agent") ? (
                <Bot size={12} className="shrink-0 text-muted" />
              ) : (
                <SquareTerminal size={12} className="shrink-0 text-muted" />
              )}
              <span className="min-w-0 truncate">{t.description || t.id}</span>
              <span className="shrink-0 text-faint tabular-nums">{elapsed(t.started, now)}</span>
              <button
                aria-label={`Stop ${t.description || t.id}`}
                title="Stop this job"
                onClick={() => onStop([t.id])}
                className="flex size-4 shrink-0 items-center justify-center rounded text-faint hover:bg-hover hover:text-fg"
              >
                <X size={11} />
              </button>
            </li>
          ))}
        </ul>
      )}
    </div>
  );
}
