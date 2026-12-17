import clsx from "clsx";
import { useQuery } from "@tanstack/react-query";
import { openUrl } from "../lib/native";
import {
  ChevronDown,
  ChevronsUpDown,
  ChevronUp,
  Image as ImageIcon,
  LoaderCircle,
  MessageSquare,
  Maximize2,
  MessageSquarePlus,
  Minimize2,
  Pencil,
  Send,
  X,
} from "lucide-react";
import { Fragment, memo, type MouseEvent, type ReactNode, useEffect, useMemo, useRef, useState } from "react";
import Markdown, { type Components } from "react-markdown";
import remarkGfm from "remark-gfm";

import { kbd } from "../lib/platform";
import { changedWords, type DiffLine, diffRows, type GapReveal, parseDiff, type Range } from "../lib/diff";
import { highlightDiff, type ThemedToken } from "../lib/highlight";
import { api, errorMessage } from "../lib/api";
import { useFileDiff, useSessions } from "../lib/queries";
import {
  type ReviewComment,
  reviewPrompt,
  reviewTarget,
  sendReview,
  useReview,
  useWorktreeComments,
} from "../lib/review";
import { useUi } from "../lib/store";
import { Button, DiffStat, ErrorText, IconButton, Textarea } from "./ui";

/** Keeps comment rows in view while the code beside them scrolls sideways. */
const PINNED = "sticky left-0 w-[100cqw] px-3";
/** A comment card, as wide as the diff pane. */
const CARD = "my-1.5 overflow-hidden rounded-xl border bg-elevated shadow-sm";

const GUTTER = "relative w-[2.5em] px-1 text-right text-faint select-none";

/** Shiki's font style bits. */
const ITALIC = 1;
const BOLD = 2;

/** A line's code, colored by its syntax tokens, with the words that changed marked. */
function Code({
  text,
  tokens,
  changed = [],
  kind,
}: {
  text: string;
  tokens: ThemedToken[] | undefined;
  changed?: Range[];
  kind: CodeLine["kind"];
}) {
  const parts: Pick<ThemedToken, "content" | "color" | "fontStyle">[] = tokens ?? [{ content: text }];
  const mark = kind === "add" ? "bg-diff-added-word" : "bg-diff-removed-word";
  const pieces: ReactNode[] = [];
  let pos = 0;
  for (const t of parts) {
    const start = pos;
    const end = (pos += t.content.length);
    const cuts = [start, ...changed.flat().filter((c) => c > start && c < end), end];
    for (let k = 0; k < cuts.length - 1; k++) {
      const [s, e] = [cuts[k], cuts[k + 1]];
      pieces.push(
        <span
          key={s}
          className={clsx(changed.some(([cs, ce]) => s >= cs && e <= ce) && mark)}
          style={{
            color: t.color,
            fontStyle: t.fontStyle && t.fontStyle & ITALIC ? "italic" : undefined,
            fontWeight: t.fontStyle && t.fontStyle & BOLD ? 600 : undefined,
          }}
        >
          {t.content.slice(s - start, e - start)}
        </span>,
      );
    }
  }
  return pieces;
}

/** Solid for added lines, striped for removed ones, like an editor's change bar. */
function EdgeMarker({ kind }: { kind: CodeLine["kind"] }) {
  if (kind === "context") return null;
  return (
    <span
      aria-hidden
      className={clsx(
        "absolute inset-y-0 left-0 w-[3px]",
        kind === "add" ? "bg-added" : "bg-[repeating-linear-gradient(-45deg,var(--removed)_0_2px,transparent_2px_4px)]",
      )}
    />
  );
}

/** Memoized, so a big diff isn't redrawn whenever something unrelated above it updates. */
const LineRow = memo(function LineRow({
  line: l,
  tokens,
  changed,
  onComment,
}: {
  line: CodeLine;
  tokens: ThemedToken[] | undefined;
  changed: Range[] | undefined;
  onComment: (key: string) => void;
}) {
  const at = anchor(l);
  return (
    <tr className={clsx("group", l.kind === "add" && "bg-diff-added", l.kind === "del" && "bg-diff-removed")}>
      <td className={GUTTER}>
        <EdgeMarker kind={l.kind} />
        {l.oldNo ?? ""}
      </td>
      <td className={GUTTER}>
        <button
          title="Comment on this line"
          onClick={() => onComment(`${at.side}:${at.line}`)}
          className="absolute top-0 right-0.5 hidden size-[19px] items-center justify-center rounded bg-accent text-accent-fg group-hover:flex pointer-coarse:inset-0 pointer-coarse:flex pointer-coarse:size-auto pointer-coarse:bg-transparent pointer-coarse:text-transparent"
        >
          <MessageSquarePlus size={11} />
        </button>
        {l.newNo ?? ""}
      </td>
      <td className="diff-code px-3 whitespace-pre">
        {l.kind !== "context" && <span className="sr-only">{l.kind === "add" ? "Added: " : "Removed: "}</span>}
        <Code text={l.text} tokens={tokens} changed={changed} kind={l.kind} />
      </td>
    </tr>
  );
});

const lineLabel = (side: "new" | "old", line: number) => (side === "old" ? `removed line ${line}` : `line ${line}`);

const REVEAL_STEP = 20;
/** Rows drawn before "Show all", so opening a huge diff stays quick. */
const FIRST_ROWS = 1500;

type CodeLine = Extract<DiffLine, { kind: "context" | "add" | "del" }>;

function anchor(l: CodeLine): { side: "new" | "old"; line: number } {
  return l.kind === "del" ? { side: "old", line: l.oldNo! } : { side: "new", line: l.newNo! };
}

export function DiffView({
  worktreePath,
  file,
  base,
  focus,
  expanded,
  onToggleExpand,
  onClose,
}: {
  worktreePath: string;
  file: string;
  base: string | null;
  /** The comment to scroll to; a new object scrolls to it again. */
  focus?: { id: string } | null;
  expanded: boolean;
  /** Undefined hides the expand button, where the diff already fills the screen. */
  onToggleExpand?: () => void;
  onClose: () => void;
}) {
  const { data, error, isLoading } = useFileDiff(worktreePath, file, base);
  const comments = useWorktreeComments(worktreePath).filter((c) => c.file === file);
  const addComment = useReview((s) => s.add);
  const [drafting, setDrafting] = useState<string | null>(null);
  const { data: sessions = [] } = useSessions();
  const activeId = useUi((s) => s.activeSession[worktreePath]);
  const setActive = useUi((s) => s.setActiveSession);
  const target = reviewTarget(
    sessions.filter((s) => s.worktreePath === worktreePath),
    activeId,
  );
  const parsed = useMemo(() => (data !== undefined ? parseDiff(data) : null), [data]);
  const words = useMemo(() => (parsed ? changedWords(parsed.lines) : new Map<number, Range[]>()), [parsed]);
  const [tokens, setTokens] = useState<Map<number, ThemedToken[]>>();
  useEffect(() => {
    setTokens(undefined);
    if (!parsed || parsed.binary) return;
    let current = true;
    highlightDiff(file, parsed.lines).then((t) => current && setTokens(t));
    return () => {
      current = false;
    };
  }, [file, parsed]);
  const [revealed, setRevealed] = useState<Record<number, GapReveal>>({});
  const [showAll, setShowAll] = useState(false);
  useEffect(() => setShowAll(false), [file]);
  const rows = useMemo(() => {
    if (!parsed) return [];
    const commented = new Set(comments.map((c) => `${c.side}:${c.line}`));
    const keep = new Set<number>();
    parsed.lines.forEach((l, i) => {
      if (l.kind !== "context") return;
      if (commented.has(`new:${l.newNo}`) || drafting === `new:${l.newNo}`) keep.add(i);
    });
    return diffRows(parsed.lines, revealed, keep);
  }, [parsed, revealed, comments, drafting]);
  const reveal = (id: number, patch: Partial<GapReveal>) =>
    setRevealed((r) => {
      const cur = r[id] ?? { head: 0, tail: 0 };
      return { ...r, [id]: { head: cur.head + (patch.head ?? 0), tail: cur.tail + (patch.tail ?? 0) } };
    });
  const shown = showAll || focus ? rows : rows.slice(0, FIRST_ROWS);
  const scroller = useRef<HTMLDivElement>(null);
  useEffect(() => {
    if (!focus || !parsed) return;
    const card = scroller.current?.querySelector(`[data-comment="${CSS.escape(focus.id)}"]`)?.firstElementChild;
    if (!card) return;
    card.scrollIntoView({ block: "center", behavior: "smooth" });
    card.animate(
      [{ boxShadow: "0 0 0 2px var(--accent)" }, { boxShadow: "0 0 0 2px var(--accent)", offset: 0.6 }, { boxShadow: "0 0 0 2px transparent" }],
      { duration: 1600 },
    );
  }, [focus, parsed]);
  const added = parsed?.lines.filter((l) => l.kind === "add").length ?? 0;
  const removed = parsed?.lines.filter((l) => l.kind === "del").length ?? 0;

  return (
    <div className="flex h-full min-h-0 flex-col">
      <div className="flex h-13 shrink-0 items-center gap-2 border-b border-line px-3">
        <span dir="rtl" title={file} className="selectable min-w-0 flex-1 truncate pl-1 text-left font-code fs-diff">
          <bdi>{file}</bdi>
        </span>
        {base && <span className="fs-diff-sm text-faint">vs {base}</span>}
        {parsed && <DiffStat insertions={added} deletions={removed} />}
        {onToggleExpand && (
          <IconButton label={kbd(expanded ? "Show the agent again (⌘I)" : "Expand the diff (⌘I)")} onClick={onToggleExpand}>
            {expanded ? <Minimize2 size={13} /> : <Maximize2 size={13} />}
          </IconButton>
        )}
        <IconButton label="Close diff" onClick={onClose}>
          <X size={14} />
        </IconButton>
      </div>
      <div ref={scroller} className="selectable @container min-h-0 flex-1 overflow-auto font-code fs-diff leading-[1.6]">
        {isLoading && <p className="p-3 text-faint">Loading diff…</p>}
        {error && (
          <div className="p-3">
            <ErrorText>{String(error)}</ErrorText>
          </div>
        )}
        {parsed?.binary && <p className="p-3 text-faint">Binary file changed.</p>}
        {parsed && !parsed.binary && parsed.lines.length === 0 && (
          <p className="p-3 text-faint">No changes in this file anymore.</p>
        )}
        {parsed && parsed.lines.length > 0 && (
          <table className="diff-table w-max min-w-full border-collapse">
            <tbody>
              {shown.map((row) => {
                if (row.kind === "gap")
                  return (
                    <GapRow
                      key={`gap:${row.id}`}
                      hidden={row.end - row.start}
                      atStart={row.start === 0}
                      atEnd={row.end === parsed.lines.length}
                      onReveal={(patch) => reveal(row.id, patch)}
                    />
                  );
                const i = row.index;
                const l = parsed.lines[i];
                if (l.kind === "hunk") return null;
                if (l.kind === "note")
                  return (
                    <tr key={i} className="text-faint">
                      <td colSpan={2} />
                      <td className="px-3 italic">{l.text}</td>
                    </tr>
                  );
                const at = anchor(l);
                const key = `${at.side}:${at.line}`;
                const here = comments.filter((c) => c.side === at.side && c.line === at.line);
                return (
                  <Fragment key={i}>
                    <LineRow line={l} tokens={tokens?.get(i)} changed={words.get(i)} onComment={setDrafting} />
                    {here.map((c) => (
                      <CommentRow key={c.id} worktreePath={worktreePath} comment={c} />
                    ))}
                    {drafting === key && (
                      <tr>
                        <td colSpan={3} className="font-sans">
                          <div className={PINNED}>
                            <CommentEditor
                              initial=""
                              where={lineLabel(at.side, at.line)}
                              submitLabel="Add comment"
                              sendTo={target?.title}
                              onSend={async (text) => {
                                await sendReview(target!, reviewPrompt([{ id: "", file, ...at, code: l.text, text }]));
                                setActive(worktreePath, target!.id);
                                setDrafting(null);
                              }}
                              onCancel={() => setDrafting(null)}
                              onSubmit={(text) => {
                                addComment(worktreePath, { file, ...at, code: l.text, text });
                                setDrafting(null);
                              }}
                            />
                          </div>
                        </td>
                      </tr>
                    )}
                  </Fragment>
                );
              })}
              {shown.length < rows.length && (
                <tr className="bg-accent/10 text-muted select-none">
                  <td colSpan={3} className="py-0.5 font-sans fs-diff-sm">
                    <div className={PINNED}>
                      <button className="rounded px-1.5 hover:bg-accent/20 hover:text-fg" onClick={() => setShowAll(true)}>
                        Show the remaining {rows.length - shown.length} lines
                      </button>
                    </div>
                  </td>
                </tr>
              )}
            </tbody>
          </table>
        )}
        {parsed && <OrphanComments worktreePath={worktreePath} lines={parsed.lines} comments={comments} />}
      </div>
    </div>
  );
}

function GapRow({
  hidden,
  atStart,
  atEnd,
  onReveal,
}: {
  hidden: number;
  atStart: boolean;
  atEnd: boolean;
  onReveal: (patch: Partial<GapReveal>) => void;
}) {
  const step = Math.min(REVEAL_STEP, hidden);
  const button = "flex items-center gap-1 rounded px-1.5 hover:bg-accent/20 hover:text-fg";
  return (
    <tr className="bg-accent/10 text-muted select-none">
      <td colSpan={3} className="py-0.5 font-sans fs-diff-sm">
        <div className={clsx(PINNED, "flex items-center gap-2")}>
          {!atStart && (
            <button className={button} title={`Show ${step} more lines below`} onClick={() => onReveal({ head: step })}>
              <ChevronDown size={12} />
              {step}
            </button>
          )}
          {!atEnd && (
            <button className={button} title={`Show ${step} more lines above`} onClick={() => onReveal({ tail: step })}>
              <ChevronUp size={12} />
              {step}
            </button>
          )}
          {hidden > step && (
            <button className={button} onClick={() => onReveal({ head: hidden })}>
              <ChevronsUpDown size={12} />
              Show all
            </button>
          )}
          <span className="text-faint">
            {hidden} unchanged {hidden === 1 ? "line" : "lines"}
          </span>
        </div>
      </td>
    </tr>
  );
}

function CommentRow({ worktreePath, comment }: { worktreePath: string; comment: ReviewComment }) {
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
function OrphanComments({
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

function CommentEditor({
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
