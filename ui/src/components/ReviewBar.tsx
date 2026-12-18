import { type ReactNode, useState } from "react";
import { Send, X } from "lucide-react";

import { errorMessage } from "../lib/api";
import { useSessions } from "../lib/queries";
import { type ReviewComment, reviewPrompt, reviewTarget, sendReview, useReview, useWorktreeComments } from "../lib/review";
import { useUi } from "../lib/store";
import { plural } from "../lib/text";
import { Button, ErrorText, IconButton, Select } from "./ui";

function LocalCommentRow({ onRemove, children }: { onRemove: () => void; children: ReactNode }) {
  return (
    <div className="group/comment -mx-1 flex min-w-0 items-center gap-1 rounded px-1 py-0.5 fs-panel-sm text-muted hover:bg-hover">
      {children}
      <IconButton
        label="Discard"
        onClick={onRemove}
        className="size-4 opacity-0 group-hover/comment:opacity-100 pointer-coarse:opacity-100"
      >
        <X size={11} />
      </IconButton>
    </div>
  );
}

export function ReviewBar({ worktreePath, onOpen }: { worktreePath: string; onOpen: (comment: ReviewComment) => void }) {
  const comments = useWorktreeComments(worktreePath);
  const clear = useReview((s) => s.clear);
  const remove = useReview((s) => s.remove);
  const removeCheck = useReview((s) => s.removeCheck);
  const { data: sessions = [] } = useSessions();
  const activeId = useUi((s) => s.activeSession[worktreePath]);
  const setActive = useUi((s) => s.setActiveSession);
  const [error, setError] = useState<string | null>(null);
  const [picked, setPicked] = useState<string | null>(null);
  if (comments.length === 0) return null;

  const agents = sessions.filter((s) => s.worktreePath === worktreePath && s.profileId && s.state.kind === "running");
  const target = agents.find((s) => s.id === picked) ?? reviewTarget(agents, activeId);
  const onLines = comments.filter((c) => !c.check);
  const checks = [...new Set(comments.flatMap((c) => (c.check ? [c.check] : [])))];

  async function send() {
    if (!target) return;
    setError(null);
    try {
      await sendReview(target, reviewPrompt(comments));
      setActive(worktreePath, target.id);
      clear(worktreePath);
    } catch (e) {
      setError(errorMessage(e));
    }
  }

  return (
    <div className="flex flex-col gap-3 border-t border-line p-5">
      <div className="flex flex-col gap-0.5">
        <div className="flex items-baseline justify-between">
          <span className="fs-panel font-medium">{plural(comments.length, "local comment")}</span>
          <button
            className="fs-panel-sm text-muted hover:text-fg pointer-coarse:-m-2.5 pointer-coarse:p-2.5"
            title="Discard all local comments"
            onClick={() => clear(worktreePath)}
          >
            Discard
          </button>
        </div>
        <span className="fs-panel-xs text-faint">
          Sent to an agent, never to the pull request. Refining or discarding one leaves the pull request as it is.
        </span>
      </div>
      <div className="-mx-1 flex max-h-32 flex-col overflow-y-auto px-1">
        {onLines.map((c) => (
          <LocalCommentRow key={c.id} onRemove={() => remove(worktreePath, c.id)}>
            <button
              onClick={() => onOpen(c)}
              title={c.text}
              className="flex min-w-0 flex-1 items-baseline gap-2 text-left hover:text-fg"
            >
              <span className="shrink-0 font-mono">
                {c.file.split("/").pop()}:{c.line}
              </span>
              <span className="min-w-0 truncate text-faint">{c.text}</span>
            </button>
          </LocalCommentRow>
        ))}
        {checks.map((name) => (
          <LocalCommentRow key={name} onRemove={() => removeCheck(worktreePath, name)}>
            <span className="min-w-0 flex-1 truncate">Failed check: {name}</span>
          </LocalCommentRow>
        ))}
      </div>
      {agents.length > 1 && target && (
        <label className="flex items-center gap-2 fs-panel-sm text-muted">
          To
          <Select
            value={target.id}
            onChange={(e) => setPicked(e.target.value)}
            className="h-7 min-w-0 flex-1 fs-panel"
          >
            {agents.map((a, i) => (
              <option key={a.id} value={a.id}>
                {a.title} {i + 1}
                {a.id === activeId ? " (open tab)" : ""}
              </option>
            ))}
          </Select>
        </label>
      )}
      <Button
        variant="primary"
        onClick={send}
        disabled={!target}
        title={target ? `Paste the review into ${target.title} and submit it` : undefined}
      >
        <Send size={12} />
        {target ? `Send to ${target.title}` : "Send to agent"}
      </Button>
      {!target && <p className="fs-panel-sm text-faint">Start an agent in this worktree to send the review.</p>}
      <ErrorText>{error}</ErrorText>
    </div>
  );
}
