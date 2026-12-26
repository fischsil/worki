import clsx from "clsx";
import { ChevronRight, LoaderCircle } from "lucide-react";
import { useState } from "react";

import { type SessionInfo } from "../lib/api";
import { AgentIcon } from "./AgentIcon";
import { ChatImages, Item, MarkdownText, relative, type Tool } from "./ChatView";
import { RUN_AGENT_TOOLS, useDelegation } from "./ChatActivity";

/** One line saying what the tool call does. */
export function summary(name: string, input: Record<string, unknown>, root: string): string {
  const str = (key: string) => (typeof input[key] === "string" ? (input[key] as string) : "");
  switch (name) {
    case "Bash":
      return str("description") || str("command");
    case "Read":
    case "Write":
    case "Edit":
    case "MultiEdit":
    case "NotebookEdit":
      return relative(input.file_path ?? input.notebook_path, root);
    case "Grep":
    case "Glob":
      return str("pattern");
    case "WebFetch":
      return str("url");
    case "WebSearch":
      return str("query");
    case "Task":
    case "Agent":
      return str("description");
    case "TodoWrite":
      return "Updated the to-do list";
    default: {
      const first = Object.values(input).find((v) => typeof v === "string");
      return typeof first === "string" ? first : "";
    }
  }
}

export function ToolCall({ tool, session }: { tool: Tool; session: SessionInfo }) {
  if (RUN_AGENT_TOOLS.has(tool.name)) return <DelegatedCall tool={tool} />;
  return <PlainToolCall tool={tool} session={session} />;
}

function DelegatedCall({ tool }: { tool: Tool }) {
  const delegated = useDelegation(tool)!;
  const [open, setOpen] = useState(false);
  const failed = tool.result?.isError;
  return (
    <div className="flex flex-col">
      <button
        onClick={() => setOpen((o) => !o)}
        className="flex min-w-0 items-center gap-1.5 rounded px-1 py-0.5 text-left fs-chat-xs text-muted hover:bg-hover hover:text-fg"
      >
        <ChevronRight size={12} className={clsx("shrink-0 transition-transform", open && "rotate-90")} />
        <AgentIcon command={delegated.command} size={15} />
        <span className={clsx("shrink-0 font-medium", failed ? "text-removed" : "text-fg")}>{delegated.name}</span>
        <span className="min-w-0 truncate">{delegated.task}</span>
        {!tool.result && (
          <span className="flex shrink-0 items-center gap-1 text-faint">
            <LoaderCircle size={11} className="animate-spin" />
            Working in {delegated.name}
            {delegated.where && ` · ${delegated.where}`}
          </span>
        )}
      </button>
      <Progress tool={tool} />
      {open && (
        <div className="ml-4 flex flex-col gap-2 border-l border-line py-1 pl-3">
          <MarkdownText text={delegated.task} />
          {tool.result &&
            (failed ? (
              <Output text={tool.result.output} error />
            ) : (
              <MarkdownText text={tool.result.output} />
            ))}
        </div>
      )}
    </div>
  );
}

function Progress({ tool }: { tool: Tool }) {
  if (tool.result || !tool.progress) return null;
  return <span className="ml-5 min-w-0 truncate px-1 fs-chat-xs text-faint">{tool.progress}</span>;
}

function PlainToolCall({ tool, session }: { tool: Tool; session: SessionInfo }) {
  const root = session.worktreePath;
  const [open, setOpen] = useState(false);
  const failed = tool.result?.isError;
  return (
    <div className="flex flex-col">
      <button
        onClick={() => setOpen((o) => !o)}
        className="flex min-w-0 items-center gap-1.5 rounded px-1 py-0.5 text-left fs-chat-xs text-muted hover:bg-hover hover:text-fg"
      >
        <ChevronRight size={12} className={clsx("shrink-0 transition-transform", open && "rotate-90")} />
        <span className={clsx("shrink-0 font-medium", failed ? "text-removed" : "text-fg")}>{tool.name}</span>
        <span className="min-w-0 truncate font-mono fs-chat-xs">{summary(tool.name, tool.input, root)}</span>
        {!tool.result && <LoaderCircle size={11} className="shrink-0 animate-spin" />}
      </button>
      <Progress tool={tool} />
      {open && (
        <div className="ml-4 flex flex-col gap-2 border-l border-line py-1 pl-3">
          <ToolInput name={tool.name} input={tool.input} />
          {tool.result && <Output text={tool.result.output} error={tool.result.isError} />}
          {tool.result && <ChatImages session={session} attachments={tool.result.images} />}
          {tool.children.map((child) => (
            <Item key={child.key} item={child} session={session} />
          ))}
        </div>
      )}
    </div>
  );
}

/** What the tool was asked to do: a diff for edits, the command for shells, else the input. */
export function ToolInput({ name, input }: { name: string; input: Record<string, unknown> }) {
  if (name === "Edit" && typeof input.diff === "string") return <Diff text={input.diff} />;
  if (name === "Edit") return <Changes edits={[input]} />;
  if (name === "MultiEdit" && Array.isArray(input.edits)) return <Changes edits={input.edits as Record<string, unknown>[]} />;
  if (name === "Write" && typeof input.content === "string")
    return <Changes edits={[{ old_string: "", new_string: input.content }]} />;
  if (name === "Bash" && typeof input.command === "string")
    return <pre className="overflow-x-auto font-mono fs-chat-xs whitespace-pre-wrap">$ {input.command}</pre>;
  if (name === "ExitPlanMode" && typeof input.plan === "string") return <MarkdownText text={input.plan} />;
  return <Output text={JSON.stringify(input, null, 2)} />;
}

function Changes({ edits }: { edits: Record<string, unknown>[] }) {
  const lines = edits.flatMap((e) => [
    ...String(e.old_string ?? "")
      .split("\n")
      .filter((l, i, all) => l || i < all.length - 1)
      .map((text) => ({ kind: "del" as const, text })),
    ...String(e.new_string ?? "")
      .split("\n")
      .filter((l, i, all) => l || i < all.length - 1)
      .map((text) => ({ kind: "add" as const, text })),
  ]);
  return <Lines lines={lines} />;
}

function Diff({ text }: { text: string }) {
  const lines = text
    .split("\n")
    .filter((l) => l && !l.startsWith("@@") && !l.startsWith("+++") && !l.startsWith("---"))
    .map((l) =>
      l.startsWith("+")
        ? { kind: "add" as const, text: l.slice(1) }
        : l.startsWith("-")
          ? { kind: "del" as const, text: l.slice(1) }
          : { kind: "plain" as const, text: l.slice(1) },
    );
  return <Lines lines={lines} />;
}

const COLLAPSED = 12;

function Lines({ lines }: { lines: { kind: "add" | "del" | "plain"; text: string }[] }) {
  const [all, setAll] = useState(false);
  const shown = all ? lines : lines.slice(0, COLLAPSED);
  return (
    <div className="overflow-x-auto rounded-md border border-line font-mono fs-chat-xs leading-[1.6]">
      {shown.map((l, i) => (
        <div
          key={i}
          className={clsx(
            "px-2 whitespace-pre",
            l.kind === "add" && "bg-added/10 text-added",
            l.kind === "del" && "bg-removed/10 text-removed",
          )}
        >
          {l.kind === "add" ? "+ " : l.kind === "del" ? "- " : ""}
          {l.text || " "}
        </div>
      ))}
      {lines.length > COLLAPSED && (
        <button onClick={() => setAll((a) => !a)} className="w-full px-2 py-0.5 text-left text-faint hover:bg-hover">
          {all ? "Show less" : `${lines.length - COLLAPSED} more lines`}
        </button>
      )}
    </div>
  );
}

function Output({ text, error }: { text: string; error?: boolean }) {
  if (!text.trim()) return null;
  const lines = text.replace(/\n$/, "").split("\n");
  return error ? (
    <div className="fs-chat-xs whitespace-pre-wrap text-removed">{text}</div>
  ) : (
    <Lines lines={lines.map((t) => ({ kind: "plain", text: t }))} />
  );
}
