import clsx from "clsx";
import { useQuery } from "@tanstack/react-query";
import { openUrl } from "../lib/native";
import { Image as ImageIcon, LoaderCircle, MessageSquare, Pencil, Send, X } from "lucide-react";
import { Fragment, type MouseEvent, type ReactNode, useEffect, useMemo, useRef, useState } from "react";
import Markdown, { type Components } from "react-markdown";
import remarkGfm from "remark-gfm";

import { kbd } from "../lib/platform";
import { type DiffLine } from "../lib/diff";
import { api, errorMessage } from "../lib/api";
import { type ReviewComment, useReview } from "../lib/review";
import { Button, ErrorText, IconButton, Textarea } from "./ui";

/** Keeps comment rows in view while the code beside them scrolls sideways. */
export const PINNED = "sticky left-0 w-[100cqw] px-3";
/** A comment card, as wide as the diff pane. */
const CARD = "my-1.5 overflow-hidden rounded-xl border bg-elevated shadow-sm";

export const lineLabel = (side: "new" | "old", line: number) => (side === "old" ? `removed line ${line}` : `line ${line}`);

export type CodeLine = Extract<DiffLine, { kind: "context" | "add" | "del" }>;

export function anchor(l: CodeLine): { side: "new" | "old"; line: number } {
  return l.kind === "del" ? { side: "old", line: l.oldNo! } : { side: "new", line: l.newNo! };
}

export function CommentRow({ worktreePath, comment }: { worktreePath: string; comment: ReviewComment }) {
  const update = useReview((s) => s.update);
  const remove = useReview((s) => s.remove);
  const [editing, setEditing] = useState(false);
  const where = lineLabel(comment.side, comment.line);
  return (
    <tr>
      <td colSpan={3} className="font-sans">
        <div className={PINNED} data-comment={comment.id}>
          {editing ? (
            <CommentEditor
              initial={comment.text}
              where={where}
              submitLabel="Save"
              onCancel={() => setEditing(false)}
              onSubmit={(text) => {
                update(worktreePath, comment.id, text);
                setEditing(false);
              }}
            />
          ) : (
            <div className={clsx(CARD, "group/comment border-line")}>
              <CommentHeader where={where}>
                <div className="flex items-center opacity-0 transition-opacity group-hover/comment:opacity-100 pointer-coarse:opacity-100">
                  <IconButton label="Refine" onClick={() => setEditing(true)}>
                    <Pencil size={12} />
                  </IconButton>
                  <IconButton label="Discard" onClick={() => remove(worktreePath, comment.id)}>
                    <X size={12} />
                  </IconButton>
                </div>
              </CommentHeader>
              <div className="cursor-text px-3 pt-0.5 pb-3" onClick={() => setEditing(true)}>
                <CommentText worktreePath={worktreePath} text={comment.text} />
              </div>
            </div>
          )}
        </div>
      </td>
    </tr>
  );
}

/** Comments whose line is no longer in the diff, e.g. after the agent changed the file. */
export function OrphanComments({
  worktreePath,
  lines,
  comments,
}: {
  worktreePath: string;
  lines: DiffLine[];
  comments: ReviewComment[];
}) {
  const shown = new Set(
    lines.flatMap((l) => (l.kind === "context" || l.kind === "add" || l.kind === "del" ? [anchor(l)] : [])).map(
      (a) => `${a.side}:${a.line}`,
    ),
  );
  const orphans = comments.filter((c) => !shown.has(`${c.side}:${c.line}`));
  if (orphans.length === 0) return null;
  return (
    <div className="border-t border-line p-3 font-sans">
      <p className="mb-2 fs-diff-sm font-semibold tracking-wide text-faint uppercase">Comments on lines not in the diff</p>
      <table className="w-full">
        <tbody>
          {orphans.map((c) => (
            <Fragment key={c.id}>
              <tr>
                <td className="font-code fs-diff-sm text-faint">
                  {c.side === "old" ? "removed line " : "line "}
                  {c.line}: {c.code.trim()}
                </td>
              </tr>
              <CommentRow worktreePath={worktreePath} comment={c} />
            </Fragment>
          ))}
        </tbody>
      </table>
    </div>
  );
}

/** GitHub writes attached images as HTML `<img>` tags; Markdown reads them as images. */
function imgTagsToMarkdown(text: string) {
  return text.replace(/<img\b[^>]*>/gi, (tag) => {
    const attr = (name: string) => tag.match(new RegExp(`\\b${name}\\s*=\\s*["']([^"']*)["']`, "i"))?.[1];
    const src = attr("src");
    return src ? `![${attr("alt") ?? "image"}](${src})` : tag;
  });
}

const commentMarkdown = (worktreePath: string): Components => ({
  a: ({ href, children }) => (
    <a
      href={href}
      onClick={(e) => {
        e.preventDefault();
        e.stopPropagation();
        if (href) openUrl(href).catch(() => {});
      }}
      className="text-accent hover:underline"
    >
      {children}
    </a>
  ),
  img: ({ src, alt }) => (
    <CommentImage worktreePath={worktreePath} src={typeof src === "string" ? src : ""} alt={alt ?? ""} />
  ),
  p: ({ children }) => <p className="my-1.5 first:mt-0 last:mb-0">{children}</p>,
  ul: ({ children }) => <ul className="my-1.5 list-disc pl-5">{children}</ul>,
  ol: ({ children }) => <ol className="my-1.5 list-decimal pl-5">{children}</ol>,
  pre: ({ children }) => (
    <pre className="my-2 overflow-x-auto rounded-md bg-hover px-3 py-2 font-code fs-diff-sm [&_code]:bg-transparent [&_code]:p-0">
      {children}
    </pre>
  ),
  code: ({ children }) => <code className="rounded bg-hover px-1 py-0.5 font-code fs-diff-sm">{children}</code>,
  blockquote: ({ children }) => <blockquote className="my-1.5 border-l-2 border-line pl-3 text-muted">{children}</blockquote>,
});

function CommentText({ worktreePath, text }: { worktreePath: string; text: string }) {
  const components = useMemo(() => commentMarkdown(worktreePath), [worktreePath]);
  return (
    <div className="fs-diff leading-relaxed break-words text-fg">
      <Markdown remarkPlugins={[remarkGfm]} components={components}>
        {imgTagsToMarkdown(text)}
      </Markdown>
    </div>
  );
}

const GITHUB_ATTACHMENT = /^https:\/\/github\.com\/(user-attachments|[^/]+\/[^/]+)\/assets\//;

/** GitHub attachments only load for signed-in users, so worki fetches them with the GitHub CLI's
 * login. An image that can't be loaded becomes a link to it. */
function CommentImage({ worktreePath, src, alt }: { worktreePath: string; src: string; alt: string }) {
  const attachment = GITHUB_ATTACHMENT.test(src);
  const { data, isLoading, isError } = useQuery({
    queryKey: ["githubImage", src],
    queryFn: () => api.githubImage(worktreePath, src),
    enabled: attachment,
    staleTime: Infinity,
    gcTime: 10 * 60_000,
    retry: false,
  });
  const [failed, setFailed] = useState(false);
  const open = (e: MouseEvent) => {
    e.stopPropagation();
    openUrl(src).catch(() => {});
  };
  if (attachment && isLoading)
    return (
      <span className="my-1.5 inline-flex items-center gap-1.5 fs-diff-sm text-faint">
        <LoaderCircle size={12} className="animate-spin" />
        Loading image…
      </span>
    );
  if (failed || !src || isError)
    return (
      <button onClick={open} className="inline-flex items-center gap-1 text-accent hover:underline">
        <ImageIcon size={12} />
        {alt || "image"}
      </button>
    );
  return (
    <img
      src={attachment ? data : src}
      alt={alt}
      loading="lazy"
      onError={() => setFailed(true)}
      onClick={open}
      className="my-1.5 max-h-80 max-w-full cursor-zoom-in rounded-lg border border-line"
    />
  );
}

function CommentHeader({ where, children }: { where: string; children?: ReactNode }) {
  return (
    <div className="flex h-8 items-center gap-2 pr-1 pl-3 fs-diff-sm text-faint">
      <span className="flex size-5 items-center justify-center rounded-full bg-accent/15 text-accent">
        <MessageSquare size={11} />
      </span>
      <span className="font-medium text-muted">Comment</span>
      <span>· {where}</span>
      <span className="flex-1" />
      {children}
    </div>
  );
}

export function CommentEditor({
  initial,
  where,
  submitLabel,
  sendTo,
  onSubmit,
  onSend,
  onCancel,
}: {
  initial: string;
  where: string;
  submitLabel: string;
  sendTo?: string;
  onSubmit: (text: string) => void;
  onSend?: (text: string) => Promise<void>;
  onCancel: () => void;
}) {
  const [text, setText] = useState(initial);
  const [error, setError] = useState<string | null>(null);
  const submit = () => text.trim() && onSubmit(text.trim());
  const canSend = !!onSend && !!sendTo;
  const card = useRef<HTMLDivElement>(null);
  const cancel = useRef(onCancel);
  cancel.current = onCancel;
  useEffect(() => {
    const onKey = (e: KeyboardEvent) => {
      if (e.key !== "Escape" || document.querySelector("[data-overlay]")) return;
      const focus = document.activeElement;
      if (focus?.matches("input, textarea, [contenteditable]") && !card.current?.contains(focus)) return;
      cancel.current();
    };
    window.addEventListener("keydown", onKey, true);
    return () => window.removeEventListener("keydown", onKey, true);
  }, []);
  const send = () => {
    if (!text.trim() || !canSend) return;
    setError(null);
    onSend(text.trim()).catch((e) => setError(errorMessage(e)));
  };
  return (
    <div ref={card} className={clsx(CARD, "border-accent/60 ring-3 ring-accent/12")}>
      <CommentHeader where={where} />
      <Textarea
        autoFocus
        rows={3}
        value={text}
        onChange={(e) => setText(e.target.value)}
        placeholder="What should the agent change here?"
        className="block resize-none rounded-none border-transparent! bg-transparent! px-3 pt-0.5 font-sans fs-diff leading-relaxed outline-none!"
        onKeyDown={(e) => {
          if (e.key === "Enter" && !e.shiftKey && !e.nativeEvent.isComposing) {
            e.preventDefault();
            if (e.metaKey || e.ctrlKey || !canSend) submit();
            else send();
          }
        }}
      />
      <div className="flex flex-wrap items-center justify-end gap-2 border-t border-line bg-panel/60 px-3 py-2 [&_button]:whitespace-nowrap">
        <span className="mr-auto hidden fs-diff-sm text-faint @2xl:inline">
          {canSend ? kbd("↩ sends now · ⌘↩ adds to the review") : "↩ adds to the review"} · Esc cancels
        </span>
        <Button variant="ghost" onClick={onCancel}>
          Cancel
        </Button>
        <Button
          variant={canSend ? undefined : "primary"}
          onClick={submit}
          disabled={!text.trim()}
          title={canSend ? kbd("⌘↩") : "↩"}
        >
          {submitLabel}
        </Button>
        {onSend && (
          <Button
            variant={canSend ? "primary" : undefined}
            onClick={send}
            disabled={!text.trim() || !canSend}
            title={canSend ? `Send only this comment to ${sendTo} now (↩)` : "Start an agent in this worktree to send comments"}
          >
            <Send size={12} />
            Send to {sendTo ?? "agent"}
          </Button>
        )}
      </div>
      {error && (
        <div className="px-3 pb-2">
          <ErrorText>{error}</ErrorText>
        </div>
      )}
    </div>
  );
}
