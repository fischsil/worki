import { useQueryClient } from "@tanstack/react-query";
import { ask as confirm } from "../lib/native";
import { openUrl } from "../lib/native";
import clsx from "clsx";
import {
  ArrowUpFromLine,
  Bot,
  CircleCheck,
  CircleDot,
  CircleX,
  ExternalLink,
  GitMerge,
  GitPullRequest,
  LoaderCircle,
  MessageSquare,
} from "lucide-react";
import { useState } from "react";

import { api, branchName, errorMessage, isRemoteBranch, type PullRequest, type Worktree } from "../lib/api";
import { keys, useBranchLog, usePullRequest, useWorktreeStatus } from "../lib/queries";
import { askPrompt } from "../lib/askPrompts";
import { useReview } from "../lib/review";
import { useUi } from "../lib/store";
import { plural } from "../lib/text";
import { toast } from "../lib/toast";
import { Button, Checkbox, ErrorText, Field, Input, Textarea } from "./ui";
import { Dialog } from "./Dialog";
import { Section, useAgentTarget, useRefreshGit } from "./BranchPanel";

/** The branch's pull request, or a way to open one. */
export function PrSection({ worktree, base }: { worktree: Worktree; base: string }) {
  const { data: pr, error, isLoading } = usePullRequest(worktree.path, !!worktree.branch);
  const { data: status } = useWorktreeStatus(worktree.path, 30_000);
  const { data: commits = [] } = useBranchLog(worktree.path, base);
  const [creating, setCreating] = useState(false);
  const [busy, setBusy] = useState(false);
  const refresh = useRefreshGit(worktree.path);
  const addComment = useReview((s) => s.add);

  const rewrites = (status?.behind ?? 0) > 0;
  const unpushed = pr?.state === "OPEN" ? (status?.ahead ?? 0) : 0;
  const remote = `origin/${worktree.branch}`;
  const target = branchName(base);

  async function push() {
    if (
      rewrites &&
      !(await confirm(
        `Replace ${remote} with the rebased branch?\n\nThe commits there are overwritten by the rebased ones. Anyone who checked out the branch has to reset to the new one. It's refused if someone pushed commits there that this branch doesn't have.`,
        { title: "Push rebased branch", kind: "warning", okLabel: "Replace" },
      ))
    )
      return;
    setBusy(true);
    try {
      await api.pushBranch(worktree.path);
      await refresh();
    } catch (e) {
      toast(errorMessage(e));
    } finally {
      setBusy(false);
    }
  }

  async function importComments(p: PullRequest) {
    setBusy(true);
    try {
      const [comments, failed] = await Promise.all([
        api.prReviewComments(worktree.path, p.number),
        p.checksFailed > 0 ? api.prFailedChecks(worktree.path, p.number) : Promise.resolve([]),
      ]);
      const current = useReview.getState().comments[worktree.path] ?? [];
      const key = (c: { file: string; side: string; line: number; text: string }) =>
        `${c.file}\0${c.side}\0${c.line}\0${c.text}`;
      const known = new Set(current.map(key));
      const newComments = comments
        .map((c) => ({
          file: c.path,
          side: c.side,
          line: c.line ?? 0,
          code: "",
          text: c.author ? `${c.author}: ${c.body}` : c.body,
        }))
        .filter((c) => !known.has(key(c)));
      for (const c of newComments) addComment(worktree.path, c);
      const knownChecks = new Set(current.map((c) => c.check));
      const added = failed.filter((f) => !knownChecks.has(f.name));
      for (const f of added) {
        addComment(worktree.path, {
          file: "",
          side: "new",
          line: 0,
          code: "",
          text: f.log ?? ([f.description, f.url].filter(Boolean).join("\n") || "No details from GitHub."),
          check: f.name,
        });
      }
      const counts = [
        newComments.length > 0 && `${newComments.length} review comment${newComments.length === 1 ? "" : "s"}`,
        added.length > 0 && `${added.length} failed check${added.length === 1 ? "" : "s"}`,
      ].filter(Boolean);
      toast(
        counts.length === 0
          ? "No new review comments or failed checks."
          : `Added ${counts.join(" and ")} as local comments; send them to the agent below.`,
        "info",
      );
    } catch (e) {
      toast(errorMessage(e));
    } finally {
      setBusy(false);
    }
  }

  return (
    <Section title="Pull request" scroll className="mt-auto max-h-[45%] gap-3.5 border-t border-b-0 pb-5">
      {isLoading && <p className="fs-panel text-faint">Checking GitHub…</p>}
      {error && <p className="fs-panel text-removed">{errorMessage(error)}</p>}
      {!isLoading && !error && !pr && (
        <p className="fs-panel text-faint">
          {commits.length === 0
            ? "None yet. Once the branch has commits, you can open one here."
            : `None yet. Creating one pushes ${worktree.branch} and opens it on GitHub.`}
        </p>
      )}
      {!isLoading && !error && !pr && (
        <Button
          className="self-start"
          onClick={() => setCreating(true)}
          disabled={commits.length === 0}
          title={commits.length === 0 ? "Commit something first" : undefined}
        >
          <GitPullRequest size={13} />
          Create pull request…
        </Button>
      )}
      {pr && (
        <>
          <button
            onClick={() => openUrl(pr.url).catch((e) => toast(`Couldn't open the pull request: ${errorMessage(e)}`))}
            className="flex items-start gap-2 text-left leading-snug fs-panel hover:text-accent"
            title="Open on GitHub"
          >
            <PrStateIcon pr={pr} className="mt-px" />
            <span className="min-w-0 flex-1">
              <span className="text-muted">#{pr.number}</span> {pr.title}
              <ExternalLink size={10} className="ml-1 inline text-faint" />
            </span>
          </button>
          {pr.state === "OPEN" && (
            <p className={clsx("fs-panel-sm", pr.base === target ? "text-faint" : "text-warn")}>
              Targets <span className="font-mono">origin/{pr.base}</span>
              {pr.base !== target &&
                `, but this branch targets ${base}.${isRemoteBranch(base) ? " Pick the target again to move it." : ""}`}
            </p>
          )}
          <Checks pr={pr} />
          {unpushed > 0 && (
            <p className={clsx("fs-panel-sm", rewrites ? "text-warn" : "text-faint")}>
              {rewrites ? "Force pushes over " : "Pushes to "}
              <span className="font-mono">{remote}</span>
            </p>
          )}
          <div className="mt-1 flex flex-wrap gap-2">
            {unpushed > 0 && (
              <Button
                onClick={push}
                disabled={busy}
                variant={rewrites ? "danger" : "secondary"}
                title={rewrites ? `Overwrites ${remote} on GitHub with the rebased branch` : undefined}
              >
                <ArrowUpFromLine size={13} />
                {rewrites ? "Force push…" : `Push ${plural(unpushed, "commit")}`}
              </Button>
            )}
            {pr.state === "OPEN" && (
              <Button
                onClick={() => importComments(pr)}
                disabled={busy}
                title="Add the PR's review comments, and the errors of its failed checks, to this worktree's review"
              >
                <MessageSquare size={13} />
                {pr.checksFailed > 0 ? "Get review comments and failures" : "Get review comments"}
              </Button>
            )}
          </div>
        </>
      )}
      {creating && (
        <CreatePrDialog
          worktree={worktree}
          base={base}
          defaultTitle={commits[commits.length - 1]?.subject ?? ""}
          defaultBody={[...commits].reverse().map((c) => `- ${c.subject}`).join("\n")}
          onClose={() => setCreating(false)}
        />
      )}
    </Section>
  );
}

export function PrStateIcon({ pr, size = 14, className }: { pr: PullRequest; size?: number; className?: string }) {
  if (pr.state === "MERGED") return <GitMerge size={size} className={clsx(className, "shrink-0 text-[#8250df]")} />;
  if (pr.state === "CLOSED") return <GitPullRequest size={size} className={clsx(className, "shrink-0 text-removed")} />;
  return <GitPullRequest size={size} className={clsx(className, "shrink-0", pr.isDraft ? "text-faint" : "text-added")} />;
}

function Checks({ pr }: { pr: PullRequest }) {
  const total = pr.checksPassed + pr.checksFailed + pr.checksPending;
  if (total === 0) return null;
  return (
    <span className="flex items-center gap-3 fs-panel-sm text-muted">
      {pr.checksFailed > 0 && (
        <span className="flex items-center gap-1 text-removed" title="Checks that failed on GitHub">
          <CircleX size={12} /> {pr.checksFailed} failed
        </span>
      )}
      {pr.checksPending > 0 && (
        <span className="flex items-center gap-1 text-warn" title="Checks still running on GitHub">
          <CircleDot size={12} /> {pr.checksPending} running
        </span>
      )}
      {pr.checksPassed > 0 && (
        <span className="flex items-center gap-1 text-added" title="Checks that passed on GitHub">
          <CircleCheck size={12} /> {pr.checksPassed} passed
        </span>
      )}
    </span>
  );
}

function CreatePrDialog({
  worktree,
  base,
  defaultTitle,
  defaultBody,
  onClose,
}: {
  worktree: Worktree;
  base: string;
  defaultTitle: string;
  defaultBody: string;
  onClose: () => void;
}) {
  const qc = useQueryClient();
  const saved = useUi((s) => s.prDrafts[worktree.path]);
  const setSaved = useUi((s) => s.setPrDraft);
  const [title, setTitle] = useState(saved?.title ?? defaultTitle);
  const [body, setBody] = useState(saved?.body ?? defaultBody);
  const [draft, setDraft] = useState(false);
  const [busy, setBusy] = useState(false);
  const target = branchName(base);
  const [error, setError] = useState<string | null>(null);
  const { writer } = useAgentTarget(worktree.path);
  const [writing, setWriting] = useState(false);

  async function write() {
    setWriting(true);
    setError(null);
    try {
      const draft = await api.draftPullRequest(
        worktree.path,
        base,
        askPrompt("pullRequest", { base: target }),
        writer,
      );
      setTitle(draft.title);
      setBody(draft.body);
      setSaved(worktree.path, draft);
    } catch (e) {
      setError(errorMessage(e));
    } finally {
      setWriting(false);
    }
  }

  async function create() {
    setBusy(true);
    setError(null);
    try {
      const pr = await api.createPullRequest(worktree.path, target, title.trim(), body, draft);
      qc.setQueryData(keys.pullRequest(worktree.path), pr);
      setSaved(worktree.path, null);
      await qc.invalidateQueries({ queryKey: keys.status(worktree.path) });
      onClose();
    } catch (e) {
      setError(errorMessage(e));
    } finally {
      setBusy(false);
    }
  }

  return (
    <Dialog
      title="Create pull request"
      onClose={onClose}
      width={560}
      footer={
        <>
          <Button
            className="mr-auto"
            onClick={write}
            disabled={writing || busy}
            title="Let the agent write the title and description from the branch's commits and diff"
          >
            {writing ? <LoaderCircle size={13} className="animate-spin" /> : <Bot size={13} />}
            {writing ? "Writing…" : "Ask agent"}
          </Button>
          <Button variant="ghost" onClick={onClose}>
            Cancel
          </Button>
          <Button variant="primary" onClick={create} disabled={busy || writing || !title.trim()}>
            {busy && <LoaderCircle size={13} className="animate-spin" />}
            {busy ? "Pushing…" : "Push and create"}
          </Button>
        </>
      }
    >
      <p className="text-xs text-muted">
        Pushes to <span className="font-mono text-fg">origin/{worktree.branch}</span> and opens a pull request into{" "}
        <span className="font-mono text-fg">{target}</span> with the GitHub CLI.
      </p>
      <Field label="Title">
        <Input
          value={title}
          onChange={(e) => {
            setTitle(e.target.value);
            if (saved) setSaved(worktree.path, { title: e.target.value, body });
          }}
          disabled={writing}
          autoFocus
        />
      </Field>
      <Field label="Description">
        <Textarea
          rows={8}
          value={body}
          onChange={(e) => {
            setBody(e.target.value);
            if (saved) setSaved(worktree.path, { title, body: e.target.value });
          }}
          disabled={writing}
          className="font-mono text-xs"
        />
      </Field>
      <Checkbox checked={draft} onChange={setDraft}>
        <span className="text-[13px]">Open as draft</span>
      </Checkbox>
      <ErrorText>{error}</ErrorText>
    </Dialog>
  );
}
