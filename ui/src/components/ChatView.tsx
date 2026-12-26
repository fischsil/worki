import { useQuery } from "@tanstack/react-query";
import clsx from "clsx";
import { Check, CircleAlert, Clock, LoaderCircle, Paperclip, Smartphone, X } from "lucide-react";
import { isValidElement, memo, type ReactNode, useContext, useLayoutEffect, useMemo, useRef, useState } from "react";
import Markdown, { type Components, defaultUrlTransform } from "react-markdown";
import remarkGfm from "remark-gfm";

import { api, errorMessage, type SentAttachment, type SessionInfo } from "../lib/api";
import { openUrl } from "../lib/native";
import { type ChatItem, useChat } from "../lib/chat";
import { keys } from "../lib/queries";
import { type RunTarget } from "../lib/runSnippet";
import { useAsyncAction } from "../lib/useAsyncAction";
import { ChatVisual, ImageViewer, VISUAL_LANGUAGES } from "./ChatVisual";
import { CodeBlock, RunTargetContext, SnippetScope } from "./CodeBlock";
import { Button, ErrorText } from "./ui";
import { Activity } from "./ChatActivity";
import { Composer, resolvedLabel } from "./ChatComposer";
import { PermissionCard } from "./ChatCards";
import { ToolCall } from "./ChatTools";

export type Permission = Extract<ChatItem, { kind: "permission" }>;
export type Tool = Extract<ChatItem, { kind: "tool" }>;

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

export const Item = memo(function Item({ item, session }: { item: ChatItem; session: SessionInfo }) {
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
  img: ({ src, alt }) => <MarkdownImage src={typeof src === "string" ? src : ""} alt={alt ?? ""} />,
  table: ({ children }) => (
    <div className="my-2 overflow-x-auto">
      <table className="fs-chat-xs [&_td]:border [&_td]:border-line [&_td]:px-2 [&_td]:py-1 [&_th]:border [&_th]:border-line [&_th]:px-2 [&_th]:py-1">
        {children}
      </table>
    </div>
  ),
};

const isWebUrl = (src: string) => /^(https?:)?\/\//i.test(src);

/** `file:` links name image files too; react-markdown would drop them. */
const urlTransform = (url: string, key: string) => (key === "src" && url.startsWith("file:") ? url : defaultUrlTransform(url));

function filePath(src: string) {
  const path = src.replace(/^file:(\/\/(localhost)?(?=\/))?/, "");
  try {
    return decodeURIComponent(path);
  } catch {
    return path;
  }
}

function MarkdownImage({ src, alt }: { src: string; alt: string }) {
  const target = useContext(RunTargetContext);
  if (isWebUrl(src)) return <ViewableImage src={src} name={alt} className="max-h-96" />;
  if (!target || !src) return <ImageFailed name={src || alt} />;
  return <AgentImage target={target} path={filePath(src)} alt={alt} />;
}

function AgentImage({ target, path, alt }: { target: RunTarget; path: string; alt: string }) {
  const message = useContext(SnippetScope);
  const { data: url, error } = useQuery({
    queryKey: keys.chatImageFile(target.sessionId, message, path),
    queryFn: () => api.chatImageFile(target.worktreePath, path),
    staleTime: Infinity,
    retry: false,
    refetchOnWindowFocus: false,
    refetchOnReconnect: false,
  });
  if (error) return <ImageFailed name={path} reason={errorMessage(error)} />;
  if (!url) return <ImagePlaceholder />;
  return <ViewableImage src={url} name={alt || path} className="max-h-96" />;
}

function ViewableImage({ src, name, className }: { src: string; name: string; className: string }) {
  const [viewing, setViewing] = useState(false);
  const [failed, setFailed] = useState(false);
  if (failed) return <ImageFailed name={name || src} />;
  return (
    <>
      <button onClick={() => setViewing(true)} title={name} className="max-w-full overflow-hidden rounded-md border border-line">
        <img src={src} alt={name} onError={() => setFailed(true)} className={clsx("block max-w-full object-contain", className)} />
      </button>
      {viewing && <ImageViewer src={src} onClose={() => setViewing(false)} />}
    </>
  );
}

const ImagePlaceholder = () => <span className="inline-block size-24 animate-pulse rounded-md border border-line bg-hover" />;

const ImageFailed = ({ name, reason }: { name: string; reason?: string }) => (
  <span className="fs-chat-xs text-muted">
    Couldn't load the image {name}
    {reason && `: ${reason}`}
  </span>
);

export function MarkdownText({ text }: { text: string }) {
  return (
    <div className="fs-chat break-words">
      <Markdown remarkPlugins={[remarkGfm]} components={markdown} urlTransform={urlTransform}>
        {text}
      </Markdown>
    </div>
  );
}

export function relative(path: unknown, root: string): string {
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

export function ChatImages({ session, attachments }: { session: SessionInfo; attachments: SentAttachment[] }) {
  const images = attachments.filter((a): a is SentAttachment & { image: number } => a.image !== null);
  if (images.length === 0) return null;
  return (
    <div className="flex flex-wrap gap-1.5">
      {images.map((a) => (
        <ChatImage key={a.image} session={session} image={a.image} name={a.name} />
      ))}
    </div>
  );
}

function ChatImage({ session, image, name }: { session: SessionInfo; image: number; name: string }) {
  const { data: url } = useQuery({
    queryKey: keys.chatImage(session.id, image),
    queryFn: () => api.chatImage(session.id, image),
    staleTime: Infinity,
  });
  return url ? <ViewableImage src={url} name={name} className="max-h-60" /> : <ImagePlaceholder />;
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
