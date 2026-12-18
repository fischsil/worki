import clsx from "clsx";
import { ChevronDown, ChevronsUpDown, ChevronUp, Maximize2, MessageSquarePlus, Minimize2, X } from "lucide-react";
import { Fragment, memo, type ReactNode, useEffect, useMemo, useRef, useState } from "react";

import { kbd } from "../lib/platform";
import { changedWords, diffRows, type GapReveal, parseDiff, type Range } from "../lib/diff";
import { highlightDiff, type ThemedToken } from "../lib/highlight";
import { useFileDiff, useSessions } from "../lib/queries";
import { reviewPrompt, reviewTarget, sendReview, useReview, useWorktreeComments } from "../lib/review";
import { useUi } from "../lib/store";
import { DiffStat, ErrorText, IconButton } from "./ui";
import { anchor, type CodeLine, CommentEditor, CommentRow, lineLabel, OrphanComments, PINNED } from "./DiffComments";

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

const REVEAL_STEP = 20;
/** Rows drawn before "Show all", so opening a huge diff stays quick. */
const FIRST_ROWS = 1500;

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
