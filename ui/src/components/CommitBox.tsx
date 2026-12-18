import { Bot, GitCommitHorizontal, LoaderCircle } from "lucide-react";
import { useEffect, useState } from "react";
import { create } from "zustand";

import { api, type CommitDraft, errorMessage } from "../lib/api";
import { useBranchLog } from "../lib/queries";
import { kbd } from "../lib/platform";
import { askPrompt } from "../lib/askPrompts";
import { Button, ErrorText, Textarea } from "./ui";
import { useAgentTarget, useRefreshGit } from "./BranchPanel";

interface CommitState {
  message: string;
  since?: string;
  drafts: CommitDraft[] | null;
  writing: boolean;
}

const NO_COMMIT: CommitState = { message: "", drafts: null, writing: false };

/** Per worktree, so the message and the agent's answer survive switching tabs. */
const useCommits = create<{
  byWorktree: Record<string, CommitState>;
  update: (worktreePath: string, change: Partial<CommitState>) => void;
}>((set) => ({
  byWorktree: {},
  update: (path, change) =>
    set((s) => ({ byWorktree: { ...s.byWorktree, [path]: { ...(s.byWorktree[path] ?? NO_COMMIT), ...change } } })),
}));

/** Message box and Commit button under the uncommitted files. */
export function CommitBox({ worktreePath, files, total }: { worktreePath: string; files: string[]; total: number }) {
  const { message, since, drafts, writing } = useCommits((s) => s.byWorktree[worktreePath] ?? NO_COMMIT);
  const update = useCommits((s) => s.update);
  const { data: log } = useBranchLog(worktreePath, null);
  const setMessage = (message: string) => update(worktreePath, { message, since: log?.[0]?.sha });
  const setDrafts = (drafts: CommitDraft[] | null) => update(worktreePath, { drafts });
  const setWriting = (writing: boolean) => update(worktreePath, { writing });
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState<string | null>(null);
  const refresh = useRefreshGit(worktreePath);
  const { writer, writerName } = useAgentTarget(worktreePath);
  useEffect(() => {
    const subject = message.trim().split("\n")[0].trim();
    if (!log || !subject) return;
    if (since === undefined) return update(worktreePath, { since: log[0]?.sha ?? "" });
    const known = since ? log.findIndex((c) => c.sha === since) : log.length;
    if (known >= 0 && log.slice(0, known).some((c) => c.subject.trim() === subject))
      update(worktreePath, { message: "", since: undefined });
  }, [log, message, since, update, worktreePath]);

  const blocked =
    files.length === 0 ? "Check at least one file to commit." : !message.trim() ? "Write a commit message to commit." : null;

  async function write() {
    setWriting(true);
    setError(null);
    try {
      const commits = await api.draftCommits(worktreePath, files, askPrompt("commitMessage"), { ...writer, fork: null });
      if (commits.length === 1) setMessage(commits[0].message);
      else setDrafts(commits);
    } catch (e) {
      setError(errorMessage(e));
    } finally {
      setWriting(false);
    }
  }

  async function commit() {
    if (blocked) return;
    setBusy(true);
    setError(null);
    try {
      await api.commitChanges(worktreePath, files, message);
      setMessage("");
      await refresh();
    } catch (e) {
      setError(errorMessage(e));
    } finally {
      setBusy(false);
    }
  }

  async function commitAll(commits: CommitDraft[]) {
    setBusy(true);
    setError(null);
    let left = commits;
    try {
      for (const c of commits) {
        await api.commitChanges(worktreePath, c.files, c.message);
        left = left.slice(1);
      }
      update(worktreePath, { drafts: null, message: "", since: undefined });
    } catch (e) {
      setDrafts(left);
      setError(errorMessage(e));
    } finally {
      setBusy(false);
      await refresh();
    }
  }

  if (drafts)
    return (
      <div className="flex flex-col gap-3 border-t border-line p-5">
        <span className="fs-panel font-medium">{drafts.length} commits</span>
        {drafts.map((d, i) => (
          <div key={i} className="flex flex-col gap-1">
            <Textarea
              rows={2}
              maxRows={8}
              value={d.message}
              onChange={(e) => setDrafts(drafts.map((x, j) => (j === i ? { ...x, message: e.target.value } : x)))}
              disabled={busy}
              className="fs-panel"
            />
            <span className="truncate font-mono fs-panel-xs text-faint" title={d.files.join("\n")}>
              {d.files.join(", ")}
            </span>
          </div>
        ))}
        <div className="flex gap-2">
          <Button
            variant="primary"
            className="flex-1"
            onClick={() => commitAll(drafts)}
            disabled={busy || drafts.some((d) => !d.message.trim())}
          >
            {busy ? <LoaderCircle size={12} className="animate-spin" /> : <GitCommitHorizontal size={13} />}
            Commit all {drafts.length}
          </Button>
          <Button onClick={() => setDrafts(null)} disabled={busy}>
            Discard
          </Button>
        </div>
        <ErrorText>{error}</ErrorText>
      </div>
    );

  return (
    <div className="flex flex-col gap-3 border-t border-line p-5">
      <Textarea
        rows={2}
        maxRows={12}
        value={message}
        onChange={(e) => setMessage(e.target.value)}
        placeholder={writing ? "Writing…" : "Commit message"}
        disabled={writing}
        className="fs-panel"
        onKeyDown={(e) => e.key === "Enter" && (e.metaKey || e.ctrlKey) && commit()}
      />
      <div className="flex gap-2">
        <Button
          variant="primary"
          className="flex-1"
          onClick={commit}
          disabled={busy || writing || !!blocked}
          title={blocked ?? kbd(`Commit ${files.length} of ${total} uncommitted ${total === 1 ? "file" : "files"} (⌘↩)`)}
        >
          {busy ? <LoaderCircle size={12} className="animate-spin" /> : <GitCommitHorizontal size={13} />}
          Commit{files.length < total && ` ${files.length}/${total}`}
        </Button>
        <Button
          onClick={write}
          disabled={writing || files.length === 0}
          title={
            files.length === 0
              ? "Check at least one file first"
              : `Have ${writerName} write the commits for the checked files, split up where that makes sense`
          }
        >
          {writing ? <LoaderCircle size={12} className="animate-spin" /> : <Bot size={13} />}
          {writing ? "Writing…" : "Ask agent"}
        </Button>
      </div>
      {blocked && !error && <p className="fs-panel-sm text-faint">{blocked}</p>}
      <ErrorText>{error}</ErrorText>
    </div>
  );
}
