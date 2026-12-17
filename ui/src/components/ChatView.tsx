import { useQuery } from "@tanstack/react-query";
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
import {
  ArrowUp,
  Bot,
  Check,
  ChevronRight,
  CircleAlert,
  Clock,
  LoaderCircle,
  MessageCircleQuestion,
  Mic,
  Paperclip,
  ShieldQuestion,
  Smartphone,
  Square,
  SquareTerminal,
  X,
} from "lucide-react";
import {
  isValidElement,
  memo,
  type ReactNode,
  type SelectHTMLAttributes,
  useEffect,
  useLayoutEffect,
  useMemo,
  useRef,
  useState,
} from "react";
import Markdown, { type Components } from "react-markdown";
import remarkGfm from "remark-gfm";

import {
  type AgentProfile,
  type AgentStatusKind,
  api,
  type ChatAttachment,
  type ChatCommand,
  type ChatQuestion,
  type ChatSetting,
  errorMessage,
  type ModelChoice,
  type PermissionAnswer,
  type SentAttachment,
  type SessionInfo,
} from "../lib/api";
import { useTauriEvent } from "../lib/events";
import { open as openDialog, openUrl } from "../lib/native";
import { type Chat, type ChatItem, useChat } from "../lib/chat";
import { useDictation } from "../lib/dictation";
import { canAutoFocus, useNarrow } from "../lib/narrow";
import { riskOf } from "../lib/risk";
import { platform } from "../lib/platform";
import { keys, useAgentSettings } from "../lib/queries";
import { useUi } from "../lib/store";
import { offers } from "../lib/transport";
import { elapsed, useNow } from "../lib/time";
import { useAsyncAction } from "../lib/useAsyncAction";
import { AgentIcon } from "./AgentIcon";
import { PERMISSION_MODES } from "./AgentStatus";
import { ChatVisual, ImageViewer, VISUAL_LANGUAGES } from "./ChatVisual";
import { CodeBlock, RunTargetContext, SnippetScope } from "./CodeBlock";
import { Button, ErrorText, Textarea } from "./ui";

export type Permission = Extract<ChatItem, { kind: "permission" }>;
type Tool = Extract<ChatItem, { kind: "tool" }>;

/** An agent session shown as a conversation instead of a terminal. */
export function ChatView({ session, projectId }: { session: SessionInfo; projectId: string }) {
  const chat = useChat(session.id);
  const scroller = useRef<HTMLDivElement>(null);
  const pinned = useRef(true);
  const runTarget = useMemo(
    () => ({ projectId, worktreePath: session.worktreePath, sessionId: session.id }),
    [projectId, session.worktreePath, session.id],
  );

  useLayoutEffect(() => {
    const el = scroller.current;
    if (el && pinned.current) el.scrollTop = el.scrollHeight;
  });

  if (!chat)
    return (
      <div className="flex h-full items-center justify-center text-muted">
        <LoaderCircle size={16} className="animate-spin" />
      </div>
    );

  const running = session.state.kind === "running";
  return (
    <div data-chat className="flex h-full min-h-0 flex-col">
      <div
        ref={scroller}
        onScroll={(e) => {
          const el = e.currentTarget;
          pinned.current = el.scrollHeight - el.scrollTop - el.clientHeight < 40;
        }}
        className="min-h-0 flex-1 overflow-y-auto"
      >
        <div className="selectable mx-auto flex max-w-5xl flex-col gap-3 px-5 py-4">
          {chat.items.length === 0 && (
            <p className="py-10 text-center fs-chat-xs text-faint">Ask {session.title} something to start.</p>
          )}
          <RunTargetContext value={runTarget}>
            {chat.items.map((item) => (
              <Item key={item.key} item={item} session={session} />
            ))}
          </RunTargetContext>
          {session.activity === "working" && chat.open.length === 0 && (
            <Activity chat={chat} root={session.worktreePath} />
          )}
          {chat.exited?.error && <ErrorText>{chat.exited.error}</ErrorText>}
        </div>
      </div>
      {running && <Composer session={session} projectId={projectId} chat={chat} onSend={() => (pinned.current = true)} />}
    </div>
  );
}

const Item = memo(function Item({ item, session }: { item: ChatItem; session: SessionInfo }) {
  return (
    <SnippetScope value={item.key}>
      <ItemContent item={item} session={session} />
    </SnippetScope>
  );
});

function ItemContent({ item, session }: { item: ChatItem; session: SessionInfo }) {
  switch (item.kind) {
    case "user":
      return <UserMessage item={item} session={session} />;
    case "text":
      return <MarkdownText text={item.text} />;
    case "tool":
      return <ToolCall tool={item} session={session} />;
    case "permission":
      return item.state === "open" ? (
        <PermissionCard request={item} session={session} />
      ) : (
        <div className="flex items-center gap-1.5 fs-chat-xs text-faint">
          {item.state === "elsewhere" ? <Smartphone size={11} /> : item.state === "allowed" ? <Check size={11} /> : <X size={11} />}
          {resolvedLabel(item)}
        </div>
      );
    case "notice":
      return (
        <div
          className={clsx(
            "flex items-center gap-1.5 fs-chat-xs",
            item.tone === "error" ? "text-removed" : "text-faint",
          )}
        >
          {item.tone === "error" && <CircleAlert size={11} />}
          {item.text}
        </div>
      );
  }
}

const markdown: Components = {
  a: ({ href, children }) => (
    <a
      href={href}
      onClick={(e) => {
        e.preventDefault();
        if (href) openUrl(href).catch(() => {});
      }}
      className="text-accent underline-offset-2 hover:underline"
    >
      {children}
    </a>
  ),
  p: ({ children }) => <p className="my-1.5 leading-relaxed">{children}</p>,
  ul: ({ children }) => <ul className="my-1.5 list-disc pl-5">{children}</ul>,
  ol: ({ children }) => <ol className="my-1.5 list-decimal pl-5">{children}</ol>,
  li: ({ children }) => <li className="my-0.5">{children}</li>,
  h1: ({ children }) => <h3 className="mt-3 mb-1 fs-chat-xl font-semibold">{children}</h3>,
  h2: ({ children }) => <h3 className="mt-3 mb-1 fs-chat-lg font-semibold">{children}</h3>,
  h3: ({ children }) => <h4 className="mt-2 mb-1 font-semibold">{children}</h4>,
  blockquote: ({ children }) => <blockquote className="my-1.5 border-l-2 border-line pl-3 text-muted">{children}</blockquote>,
  pre: ({ node, children }) => {
    const code = isValidElement<{ className?: string; children?: ReactNode }>(children) ? children.props : null;
    const language = /language-(\w+)/.exec(code?.className ?? "")?.[1];
    const source = String(code?.children ?? "").replace(/\n$/, "");
    if (language && VISUAL_LANGUAGES.includes(language)) return <ChatVisual language={language} source={source} />;
    return (
      <CodeBlock language={language} source={source} offset={node?.position?.start.offset ?? 0}>
        {children}
      </CodeBlock>
    );
  },
  code: ({ children }) => <code className="rounded bg-hover px-1 py-0.5 font-mono fs-chat-sm">{children}</code>,
  table: ({ children }) => (
    <div className="my-2 overflow-x-auto">
      <table className="fs-chat-xs [&_td]:border [&_td]:border-line [&_td]:px-2 [&_td]:py-1 [&_th]:border [&_th]:border-line [&_th]:px-2 [&_th]:py-1">
        {children}
      </table>
    </div>
  ),
};

function MarkdownText({ text }: { text: string }) {
  return (
    <div className="fs-chat break-words">
      <Markdown remarkPlugins={[remarkGfm]} components={markdown}>
        {text}
      </Markdown>
    </div>
  );
}

function relative(path: unknown, root: string): string {
  const p = typeof path === "string" ? path : "";
  return p.startsWith(`${root}/`) ? p.slice(root.length + 1) : p;
}

type UserItem = Extract<ChatItem, { kind: "user" }>;

function UserMessage({ item, session }: { item: UserItem; session: SessionInfo }) {
  const files = item.attachments.filter((a) => a.image === null);
  return (
    <div
      className={clsx(
        "my-10 flex max-w-[85%] flex-col gap-1.5 self-end rounded-lg px-3 py-2 fs-chat first:mt-0 whitespace-pre-wrap wrap-anywhere",
        item.queued ? "border border-dashed border-line bg-hover" : "bg-selected",
      )}
    >
      {item.text}
      <ChatImages session={session} attachments={item.attachments} />
      {files.length > 0 && (
        <div className="flex flex-wrap gap-1">
          {files.map((a, i) => (
            <span key={i} className="flex items-center gap-1 rounded bg-hover px-1.5 py-0.5 fs-chat-xs text-muted">
              <Paperclip size={10} />
              {a.name}
            </span>
          ))}
        </div>
      )}
      {item.queued && <QueuedNote session={session} />}
    </div>
  );
}

function ChatImages({ session, attachments }: { session: SessionInfo; attachments: SentAttachment[] }) {
  const [viewing, setViewing] = useState<string | null>(null);
  const images = attachments.filter((a): a is SentAttachment & { image: number } => a.image !== null);
  if (images.length === 0) return null;
  return (
    <div className="flex flex-wrap gap-1.5">
      {images.map((a) => (
        <ChatImage key={a.image} session={session} image={a.image} name={a.name} onOpen={setViewing} />
      ))}
      {viewing && <ImageViewer src={viewing} onClose={() => setViewing(null)} />}
    </div>
  );
}

function ChatImage({ session, image, name, onOpen }: { session: SessionInfo; image: number; name: string; onOpen: (url: string) => void }) {
  const { data: url } = useQuery({
    queryKey: keys.chatImage(session.id, image),
    queryFn: () => api.chatImage(session.id, image),
    staleTime: Infinity,
  });
  if (!url) return <div className="size-24 animate-pulse rounded-md border border-line bg-hover" />;
  return (
    <button onClick={() => onOpen(url)} title={name} className="overflow-hidden rounded-md border border-line">
      <img src={url} alt={name} className="block max-h-60 max-w-full object-contain" />
    </button>
  );
}

/** Claude reads a message sent mid-turn only after its current step, which can be a long
 * command. Stopping that command, or moving it to the background, makes it read the message
 * now. */
function QueuedNote({ session }: { session: SessionInfo }) {
  const { busy, error, run } = useAsyncAction();
  const button = "h-auto px-1.5 py-0.5 fs-chat-xs";
  return (
    <div className="flex flex-col gap-1 font-sans whitespace-normal">
      <div className="flex flex-wrap items-center gap-2 fs-chat-xs text-muted">
        <Clock size={11} className="shrink-0" />
        <span>Queued until the current step finishes</span>
        <Button
          onClick={() => run(() => api.interruptChat(session.id))}
          disabled={busy}
          title="Stop the current step so the agent reads this now"
          className={button}
        >
          Send now
        </Button>
        <Button
          onClick={() => run(() => api.backgroundChatCommands(session.id))}
          disabled={busy}
          title="Move the running command to the background, where it keeps going, and start on this now"
          className={button}
        >
          Run alongside
        </Button>
      </div>
      <ErrorText>{error}</ErrorText>
    </div>
  );
}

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

const RUN_AGENT_TOOLS = new Set(["mcp__worki__run_agent", "worki.run_agent", "mcp_worki_run_agent"]);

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

function useDelegation(tool: Tool | undefined): Delegation | null {
  const profiles = useAgentSettings().data?.profiles;
  return tool ? delegation(tool, profiles) : null;
}

function Activity({ chat, root }: { chat: Chat; root: string }) {
  const now = useNow(true);
  const tools = runningTools(chat.items);
  const delegated = useDelegation(tools.at(-1));
  return (
    <div className="flex min-w-0 items-center gap-2 fs-chat-xs text-muted">
      {delegated ? <AgentIcon command={delegated.command} /> : <Spinner seed={chat.turnStarted ?? 0} />}
      <span className="shimmer min-w-0 truncate">
        {delegated ? `${delegated.name} is working on: ${delegated.task}` : activityLabel(chat, tools, root)}…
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

function BackgroundJobs({ tasks, onStop }: { tasks: Chat["background"]; onStop: (ids: string[]) => void }) {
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

function ToolCall({ tool, session }: { tool: Tool; session: SessionInfo }) {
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
function ToolInput({ name, input }: { name: string; input: Record<string, unknown> }) {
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

export function useAnswer(session: SessionInfo, request: Permission) {
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState<string | null>(null);
  const answer = async (a: PermissionAnswer) => {
    setBusy(true);
    setError(null);
    try {
      await api.answerChatPermission(session.id, request.key, a);
    } catch (e) {
      setError(errorMessage(e));
      setBusy(false);
    }
  };
  return { busy, error, answer };
}

function PermissionCard({ request, session }: { request: Permission; session: SessionInfo }) {
  if (request.questions.length > 0) return <QuestionCard request={request} session={session} />;
  return <AllowCard request={request} session={session} />;
}

function Card({ icon, title, children }: { icon: ReactNode; title: ReactNode; children: ReactNode }) {
  return (
    <div className="flex flex-col gap-2.5 rounded-lg border border-accent/40 bg-elevated p-3 shadow-sm">
      <div className="flex items-center gap-2 fs-chat font-medium">
        <span className="text-accent">{icon}</span>
        {title}
      </div>
      {children}
    </div>
  );
}

function AllowCard({ request, session }: { request: Permission; session: SessionInfo }) {
  const { busy, error, answer } = useAnswer(session, request);
  const plan = request.tool === "ExitPlanMode";
  const allow = useRef<HTMLButtonElement>(null);
  const narrow = useNarrow();
  const risk = plan ? null : riskOf(request.tool, request.input);
  useEffect(() => {
    if (canAutoFocus()) allow.current?.focus();
  }, []);
  const size = clsx(narrow && "h-10 flex-1");
  return (
    <Card
      icon={<ShieldQuestion size={14} />}
      title={plan ? "Ready to start on this plan?" : `Allow ${request.tool}?`}
    >
      {!plan && (
        <span className="truncate font-mono fs-chat-xs text-muted">
          {summary(request.tool, request.input, session.worktreePath)}
        </span>
      )}
      <ToolInput name={request.tool} input={request.input} />
      {risk && (
        <div className="flex items-start gap-2 rounded-md border border-removed/35 bg-removed/10 px-2.5 py-2 fs-chat-xs text-removed">
          <CircleAlert size={13} className="mt-px shrink-0" />
          {risk}
        </div>
      )}
      <div className="flex gap-2">
        {risk ? (
          <HoldButton className={clsx("h-7 px-3 text-[13px]", size)} disabled={busy} onDone={() => answer({ kind: "allow" })}>
            Hold to allow
          </HoldButton>
        ) : (
          <Button ref={allow} variant="primary" className={size} disabled={busy} onClick={() => answer({ kind: "allow" })}>
            {plan ? "Start" : "Allow"}
          </Button>
        )}
        <Button className={size} disabled={busy} onClick={() => answer({ kind: "deny", message: null })}>
          {plan ? "Keep planning" : "Deny"}
        </Button>
      </div>
      <ErrorText>{error}</ErrorText>
    </Card>
  );
}

const HOLD_MS = 1000;

/** A button that acts only after it is held down, against a slip of the thumb. */
function HoldButton({
  className,
  disabled,
  onDone,
  children,
}: {
  className: string;
  disabled: boolean;
  onDone: () => void;
  children: ReactNode;
}) {
  const [holding, setHolding] = useState(false);
  const timer = useRef<ReturnType<typeof setTimeout> | null>(null);
  const release = () => {
    if (timer.current) clearTimeout(timer.current);
    timer.current = null;
    setHolding(false);
  };
  useEffect(() => release, []);
  return (
    <button
      disabled={disabled}
      onPointerDown={(e) => {
        e.preventDefault();
        setHolding(true);
        timer.current = setTimeout(() => {
          release();
          onDone();
        }, HOLD_MS);
      }}
      onPointerUp={release}
      onPointerLeave={release}
      onPointerCancel={release}
      onContextMenu={(e) => e.preventDefault()}
      className={clsx(
        "relative touch-none overflow-hidden rounded-md bg-elevated font-medium select-none disabled:opacity-50",
        className,
      )}
    >
      <span
        className="absolute inset-y-0 left-0 bg-accent/45"
        style={{ width: holding ? "100%" : "0%", transition: holding ? `width ${HOLD_MS}ms linear` : "none" }}
      />
      <span className="relative">{children}</span>
    </button>
  );
}

function QuestionCard({ request, session }: { request: Permission; session: SessionInfo }) {
  const { busy, error, answer } = useAnswer(session, request);
  const [picked, setPicked] = useState<Record<string, string[]>>({});
  const [other, setOther] = useState<Record<string, string>>({});
  const value = (q: ChatQuestion) => [...(picked[q.question] ?? []), ...(other[q.question]?.trim() ? [other[q.question].trim()] : [])];
  const complete = request.questions.every((q) => value(q).length > 0);
  const submit = (answers = Object.fromEntries(request.questions.map((q) => [q.question, value(q).join(", ")]))) =>
    answer({ kind: "answers", answers });

  const choose = (q: ChatQuestion, label: string) => {
    if (!q.multiSelect && request.questions.length === 1) {
      submit({ [q.question]: label });
      return;
    }
    setPicked((p) => {
      const now = p[q.question] ?? [];
      const next = q.multiSelect ? (now.includes(label) ? now.filter((l) => l !== label) : [...now, label]) : [label];
      return { ...p, [q.question]: next };
    });
  };

  return (
    <Card icon={<MessageCircleQuestion size={14} />} title={request.questions.length === 1 ? request.questions[0].question : "Questions"}>
      {request.questions.map((q) => (
        <div key={q.question} className="flex flex-col gap-1.5">
          {request.questions.length > 1 && <span className="fs-chat-xs font-medium">{q.question}</span>}
          <div className="flex flex-col gap-1">
            {q.options.map((o) => {
              const on = picked[q.question]?.includes(o.label);
              return (
                <button
                  key={o.label}
                  disabled={busy}
                  onClick={() => choose(q, o.label)}
                  className={clsx(
                    "flex flex-col rounded-md border px-2.5 py-1.5 text-left hover:bg-hover",
                    on ? "border-accent bg-accent/10" : "border-line",
                  )}
                >
                  <span className="fs-chat">{o.label}</span>
                  {o.description && <span className="fs-chat-xs text-muted">{o.description}</span>}
                </button>
              );
            })}
            <input
              value={other[q.question] ?? ""}
              onChange={(e) => setOther((o) => ({ ...o, [q.question]: e.target.value }))}
              onKeyDown={(e) => e.key === "Enter" && complete && submit()}
              placeholder="Something else…"
              disabled={busy}
              className="h-8 rounded-md border border-line bg-panel px-2.5 fs-chat focus:border-accent focus:outline-none"
            />
          </div>
        </div>
      ))}
      <div className="flex gap-2">
        {(request.questions.length > 1 || request.questions.some((q) => q.multiSelect) || Object.values(other).some((o) => o.trim())) && (
          <Button variant="primary" disabled={busy || !complete} onClick={() => submit()}>
            Answer
          </Button>
        )}
        <Button variant="ghost" disabled={busy} onClick={() => answer({ kind: "deny", message: "The user skipped the question." })}>
          Skip
        </Button>
      </div>
      <ErrorText>{error}</ErrorText>
    </Card>
  );
}

/** The composer's unsent text survives a reload, which a phone gets on each unlock. */
const draftKey = (sessionId: string) => `worki-draft:${sessionId}`;

function matchingCommands(commands: ChatCommand[], text: string): ChatCommand[] {
  if (!/^[/$]\S*$/.test(text)) return [];
  const query = text.toLowerCase();
  return commands
    .filter((c) => c.trigger[0] === text[0] && c.trigger.toLowerCase().includes(query.slice(1)))
    .sort((a, b) => Number(!a.trigger.toLowerCase().startsWith(query)) - Number(!b.trigger.toLowerCase().startsWith(query)));
}

function CommandList({
  commands,
  picked,
  onPick,
  onChoose,
}: {
  commands: ChatCommand[];
  picked: number;
  onPick: (i: number) => void;
  onChoose: (c: ChatCommand) => void;
}) {
  const list = useRef<HTMLDivElement>(null);
  useEffect(() => {
    list.current?.children[picked]?.scrollIntoView({ block: "nearest" });
  }, [picked]);
  return (
    <div
      ref={list}
      data-overlay
      role="listbox"
      className="absolute right-0 bottom-full left-0 z-20 mb-1.5 max-h-72 overflow-y-auto rounded-lg border border-line bg-elevated p-1 shadow-lg"
    >
      {commands.map((c, i) => (
        <div
          key={c.trigger}
          role="option"
          aria-selected={i === picked}
          onMouseEnter={() => onPick(i)}
          onMouseDown={(e) => {
            e.preventDefault();
            onChoose(c);
          }}
          className={clsx("flex cursor-default items-baseline gap-2 rounded-md px-2 py-1 fs-chat-xs", i === picked && "bg-selected")}
        >
          <span className="shrink-0 font-mono text-fg">{c.trigger}</span>
          {c.argumentHint && <span className="shrink-0 font-mono text-faint">{c.argumentHint}</span>}
          {c.description && <span className="min-w-0 truncate text-muted">{c.description}</span>}
        </div>
      ))}
    </div>
  );
}

interface Pending {
  id: number;
  name: string;
  attachment: ChatAttachment;
  /** Data URL of a pasted image, for its thumbnail. */
  preview: string | null;
}

let nextPending = 0;

/** The largest image Claude's API takes. */
const MAX_IMAGE = 5 * 1024 * 1024;

function readImage(file: File): Promise<Pending> {
  return new Promise((resolve, reject) => {
    if (file.size > MAX_IMAGE) {
      reject(new Error(`${file.name || "The pasted image"} is too large to attach (images can be up to 5 MB)`));
      return;
    }
    const reader = new FileReader();
    reader.onerror = () => reject(reader.error);
    reader.onload = () => {
      const url = String(reader.result);
      resolve({
        id: nextPending++,
        name: file.name || "Pasted image",
        attachment: { kind: "image", name: file.name || "pasted image", mediaType: file.type, data: url.slice(url.indexOf(",") + 1) },
        preview: url,
      });
    };
    reader.readAsDataURL(file);
  });
}

function Composer({
  session,
  projectId,
  chat,
  onSend,
}: {
  session: SessionInfo;
  projectId: string;
  chat: Chat;
  onSend: () => void;
}) {
  const [text, setText] = useState(() => localStorage.getItem(draftKey(session.id)) ?? "");
  useEffect(() => {
    if (text) localStorage.setItem(draftKey(session.id), text);
    else localStorage.removeItem(draftKey(session.id));
  }, [session.id, text]);
  const [attached, setAttached] = useState<Pending[]>([]);
  const [sending, setSending] = useState(false);
  const [error, setError] = useState<string | null>(null);
  const input = useRef<HTMLTextAreaElement>(null);
  useEffect(() => {
    if (canAutoFocus()) input.current?.focus();
  }, [session.id]);
  const ready = !!text.trim() || attached.length > 0;
  const busy = session.activity !== "idle";
  const suggestion = !busy && !text && attached.length === 0 ? chat.suggestion : null;
  const [dismissed, setDismissed] = useState<string | null>(null);
  const [picked, setPicked] = useState(0);
  const commands = text !== dismissed ? matchingCommands(chat.commands, text) : [];
  const highlighted = Math.min(picked, commands.length - 1);
  const choose = (command: ChatCommand) => {
    setText(`${command.trigger} `);
    input.current?.focus();
  };

  const dictation = useDictation(text, setText, setError);

  async function send() {
    if (!ready || sending) return;
    dictation.cancel();
    setError(null);
    setSending(true);
    try {
      await api.sendChatMessage(session.id, text.trim(), attached.map((a) => a.attachment));
      setText("");
      setAttached([]);
      onSend();
    } catch (e) {
      setError(errorMessage(e));
    } finally {
      setSending(false);
    }
  }

  async function pick() {
    const picked = await openDialog({ multiple: true, title: "Attach files" }).catch(() => null);
    attachFiles(Array.isArray(picked) ? picked : picked ? [picked] : []);
  }

  function attachFiles(paths: string[]) {
    setAttached((a) => [
      ...a,
      ...paths.map((path) => ({
        id: nextPending++,
        name: path.split("/").pop() ?? path,
        attachment: { kind: "file" as const, path },
        preview: null,
      })),
    ]);
    input.current?.focus();
  }

  async function paste(e: React.ClipboardEvent) {
    const images = [...e.clipboardData.files].filter((f) => f.type.startsWith("image/"));
    if (images.length === 0) return;
    e.preventDefault();
    try {
      const read = await Promise.all(images.map(readImage));
      setAttached((a) => [...a, ...read]);
    } catch (err) {
      setError(errorMessage(err));
    }
  }

  const [dropping, setDropping] = useState(false);
  useTauriEvent("drag-drop", (drop) => {
    const chat = input.current?.closest("[data-chat]");
    const at = drop.position;
    const over = !!at && !!chat?.contains(document.elementFromPoint(at.x / devicePixelRatio, at.y / devicePixelRatio));
    setDropping(over && drop.type !== "drop");
    if (over && drop.type === "drop") attachFiles(drop.paths);
  });

  const stop = () => api.interruptChat(session.id).catch((e) => setError(errorMessage(e)));
  const stopJobs = (ids: string[]) => api.stopChatTasks(session.id, ids).catch((e) => setError(errorMessage(e)));
  const hasJobs = chat.background.length > 0;
  const stopAll = () => {
    if (busy) stop();
    if (hasJobs) stopJobs(chat.background.map((t) => t.id));
  };
  const stopAllRef = useRef(stopAll);
  stopAllRef.current = stopAll;
  const canStop = busy || hasJobs;
  useEffect(() => {
    if (!canStop) return;
    const onKey = (e: KeyboardEvent) => {
      // Dialogs, menus and full-window visuals close on Esc themselves.
      if (e.key !== "Escape" || document.querySelector("[data-overlay]")) return;
      const focus = document.activeElement;
      if (focus && focus !== document.body && !input.current?.closest("[data-chat]")?.contains(focus)) return;
      e.preventDefault();
      stopAllRef.current();
    };
    // Capture phase: overlays close on Esc before the event would reach a bubbling listener.
    window.addEventListener("keydown", onKey, true);
    return () => window.removeEventListener("keydown", onKey, true);
  }, [canStop]);

  return (
    <div className="shrink-0 border-t border-line px-5 py-3">
      <div className="mx-auto flex max-w-5xl flex-col gap-1.5">
        {hasJobs && <BackgroundJobs tasks={chat.background} onStop={stopJobs} />}
        <div
          className={clsx(
            "relative flex flex-col gap-1.5 rounded-lg border bg-panel px-2 py-1.5 focus-within:border-accent",
            dropping ? "border-accent bg-accent/10" : "border-line",
          )}
        >
          {commands.length > 0 && (
            <CommandList commands={commands} picked={highlighted} onPick={setPicked} onChoose={choose} />
          )}
          {attached.length > 0 && (
            <div className="flex flex-wrap gap-1.5 px-1 pt-0.5">
              {attached.map((a) => (
                <span key={a.id} className="flex items-center gap-1.5 rounded-md border border-line bg-elevated py-0.5 pr-1 pl-1.5 fs-chat-xs">
                  {a.preview ? <img src={a.preview} alt="" className="size-5 rounded object-cover" /> : <Paperclip size={11} className="text-muted" />}
                  <span className="max-w-40 truncate">{a.name}</span>
                  <button
                    aria-label={`Remove ${a.name}`}
                    onClick={() => setAttached((all) => all.filter((x) => x.id !== a.id))}
                    className="flex size-4 items-center justify-center rounded text-muted hover:bg-hover hover:text-fg"
                  >
                    <X size={10} />
                  </button>
                </span>
              ))}
            </div>
          )}
        <div className="flex items-end gap-2">
          <div className={lineBox}>
            <button
              onClick={pick}
              title="Attach files (or drop or paste them)"
              className="flex size-7 shrink-0 items-center justify-center rounded-md text-muted hover:bg-hover hover:text-fg"
            >
              <Paperclip size={14} />
            </button>
            {platform.dictation && offers("start_dictation") && (
              <button
                onClick={() => {
                  dictation.toggle();
                  input.current?.focus();
                }}
                title={dictation.listening ? "Stop dictating" : "Dictate"}
                aria-pressed={dictation.listening}
                className={clsx(
                  "flex size-7 shrink-0 items-center justify-center rounded-md",
                  dictation.listening ? "animate-pulse bg-red-500/15 text-red-500" : "text-muted hover:bg-hover hover:text-fg",
                )}
              >
                <Mic size={14} />
              </button>
            )}
          </div>
          <Textarea
            ref={input}
            rows={1}
            maxRows={10}
            value={text}
            onChange={(e) => {
              setText(e.target.value);
              setPicked(0);
            }}
            onPaste={paste}
            onKeyDown={(e) => {
              if (commands.length > 0 && !e.nativeEvent.isComposing) {
                const move = { ArrowDown: 1, ArrowUp: -1 }[e.key];
                if (move) {
                  e.preventDefault();
                  setPicked((highlighted + move + commands.length) % commands.length);
                  return;
                }
                const command = commands[highlighted];
                if (e.key === "Tab" || (e.key === "Enter" && !e.shiftKey && command.trigger !== text)) {
                  e.preventDefault();
                  choose(command);
                  return;
                }
                if (e.key === "Escape") {
                  setDismissed(text);
                  return;
                }
              }
              if (suggestion && (e.key === "Tab" || e.key === "ArrowRight") && !e.shiftKey) {
                e.preventDefault();
                setText(suggestion);
                return;
              }
              if (e.key === "Enter" && !e.shiftKey && !e.nativeEvent.isComposing) {
                e.preventDefault();
                send();
              }
            }}
            placeholder={suggestion ?? (busy ? "Add to what the agent is doing…" : `Message ${session.title}`)}
            className="flex-1 border-transparent! bg-transparent px-1 font-sans fs-chat! outline-none!"
          />
          {suggestion && (
            <div className={lineBox}>
              <kbd
                title="Press Tab to use the suggested prompt"
                className="rounded border border-line px-1 font-sans fs-chat-xs text-faint"
              >
                Tab
              </kbd>
            </div>
          )}
          <div className={lineBox}>
            {busy && !ready ? (
              <button
                onClick={stopAll}
                title={hasJobs ? "Stop, including background jobs (Esc)" : "Stop (Esc)"}
                className="flex size-7 shrink-0 items-center justify-center rounded-md bg-fg text-panel hover:opacity-80"
              >
                <Square size={11} fill="currentColor" />
              </button>
            ) : (
              <button
                onClick={send}
                disabled={!ready || sending}
                title="Send (Enter)"
                className="flex size-7 shrink-0 items-center justify-center rounded-md bg-accent text-accent-fg hover:brightness-110 disabled:opacity-40"
              >
                <ArrowUp size={14} />
              </button>
            )}
          </div>
        </div>
        </div>
        <Settings session={session} projectId={projectId} chat={chat} onError={setError} />
        <ErrorText>{error}</ErrorText>
      </div>
    </div>
  );
}

/** One line of the prompt field: the same padding, border and line height, so its buttons stay centred on the last line. */
const lineBox = "box-content flex h-[1lh] shrink-0 items-center border border-transparent py-2 text-xs fs-chat";

/** The model, permission mode and effort the agent runs with, switchable mid-conversation. */
/** Chats the remembered permission mode was applied to; only once, so the agent can still change it. */
const startedInRememberedMode = new Set<string>();

function Settings({
  session,
  projectId,
  chat,
  onError,
}: {
  session: SessionInfo;
  projectId: string;
  chat: Chat;
  onError: (e: string | null) => void;
}) {
  const [pickedModel, setPickedModel] = useState<string | null>(null);
  const { settings, options } = chat;
  const profileId = session.profileId;
  const remembered = useUi((s) => (profileId ? s.permissionModes[projectId]?.[profileId] : undefined));
  const setPermissionMode = useUi((s) => s.setPermissionMode);
  const mode = settings?.permissionMode;
  const modes = options?.permissionModes;
  useEffect(() => {
    if (!mode || !modes || startedInRememberedMode.has(session.id)) return;
    startedInRememberedMode.add(session.id);
    if (remembered && remembered !== mode && modes.includes(remembered))
      api.changeChatSetting(session.id, { kind: "permissionMode", value: remembered }).catch((e) => onError(errorMessage(e)));
  }, [session.id, mode, modes, remembered, onError]);
  const rememberAgentOptions = useUi((s) => s.rememberAgentOptions);
  useEffect(() => {
    const known = profileId && useUi.getState().agentOptions[profileId];
    if (profileId && options && JSON.stringify(known) !== JSON.stringify(options)) {
      rememberAgentOptions(profileId, options);
    }
  }, [profileId, options, rememberAgentOptions]);
  if (!settings || !options) return null;

  const models = options.models;
  const fallback = models.find((m) => m.value === "default");
  // Before its first turn the agent hasn't said which model it runs; that's its default.
  const current = settings.model
    ? (models.find((m) => m.value === pickedModel && m.model === settings.model) ??
      models.find((m) => m.model === settings.model && m.value !== "default") ??
      models.find((m) => m.model === settings.model))
    : (models.find((m) => m.value === pickedModel) ?? fallback);
  const label = (m: ModelChoice) => {
    if (m.value !== "default") return m === fallback ? m.label : `${m.label}${m.model && m.model === fallback?.model ? " (default)" : ""}`;
    const named = models.find((o) => o.value !== "default" && o.model === m.model);
    return `Default (${named?.label ?? m.model ?? "recommended"})`;
  };
  // A level the selected model doesn't have (after switching models) falls back to its default.
  const effort = settings.effort && current?.effortLevels.includes(settings.effort) ? settings.effort : "";
  const change = (setting: ChatSetting) => {
    onError(null);
    if (setting.kind === "permissionMode" && profileId) setPermissionMode(projectId, profileId, setting.value);
    api.changeChatSetting(session.id, setting).catch((e) => onError(errorMessage(e)));
  };
  return (
    <div className="flex flex-wrap items-center justify-end gap-1">
      <SettingSelect
        title="Model"
        shown={current ? label(current) : (settings.model ?? "Model")}
        value={current?.value ?? ""}
        onChange={(e) => {
          setPickedModel(e.target.value);
          change({ kind: "model", value: e.target.value });
        }}
      >
        {!current && <option value="">{settings.model ?? "Model"}</option>}
        {models.map((m) => (
          <option key={m.value} value={m.value} title={m.description ?? undefined}>
            {label(m)}
          </option>
        ))}
      </SettingSelect>
      {current && current.effortLevels.length > 0 && (
        <SettingSelect
          title="Effort"
          shown={effort ? `${effort} effort` : "Default effort"}
          value={effort}
          onChange={(e) => change({ kind: "effort", value: e.target.value })}
        >
          {!effort && <option value="">Default effort</option>}
          {current.effortLevels.map((level) => (
            <option key={level} value={level}>
              {level} effort
            </option>
          ))}
        </SettingSelect>
      )}
      <SettingSelect
        title="Permissions"
        shown={settings.permissionMode ? (PERMISSION_MODES[settings.permissionMode] ?? settings.permissionMode) : "Permissions"}
        value={settings.permissionMode ?? ""}
        onChange={(e) => change({ kind: "permissionMode", value: e.target.value })}
      >
        {settings.permissionMode && !options.permissionModes.includes(settings.permissionMode) && (
          <option value={settings.permissionMode}>
            {PERMISSION_MODES[settings.permissionMode] ?? settings.permissionMode}
          </option>
        )}
        {options.permissionModes.map((mode) => (
          <option key={mode} value={mode}>
            {PERMISSION_MODES[mode] ?? mode}
          </option>
        ))}
      </SettingSelect>
    </div>
  );
}

/** A select as wide as its current label, which a native select can't be: it's sized to its longest option. */
function resolvedLabel(item: Permission) {
  if (item.state === "elsewhere") return "Answered elsewhere";
  const allowed = item.state === "allowed";
  if (item.questions.length > 0) return allowed ? "Answered" : "Not answered";
  return `${allowed ? "Allowed" : "Denied"} ${item.tool}`;
}

function SettingSelect({ shown, title, ...props }: SelectHTMLAttributes<HTMLSelectElement> & { shown: string }) {
  return (
    <label
      title={title}
      className="relative flex h-6 max-w-64 min-w-0 cursor-pointer items-center rounded-md px-2 fs-chat-xs text-muted hover:bg-hover hover:text-fg has-[:focus-visible]:ring-1 has-[:focus-visible]:ring-accent"
    >
      <span className="truncate">{shown}</span>
      <select {...props} aria-label={title} className="absolute inset-0 cursor-pointer appearance-none opacity-0" />
    </label>
  );
}
