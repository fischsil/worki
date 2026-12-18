import { useQueryClient } from "@tanstack/react-query";
import clsx from "clsx";
import { Bot, ChevronDown, ChevronRight, GitCommitHorizontal, RefreshCw } from "lucide-react";
import { type ReactNode, useState } from "react";

import {
  api,
  branchName,
  canChat,
  type CommitInfo,
  DEFAULT_WRITER_COMMAND,
  errorMessage,
  type GitOperation,
  isRemoteBranch,
  projectOfWorktree,
  type PullRequest,
  type SessionInfo,
  type Writer,
} from "../lib/api";
import { keys, useAgentSettings, useBranches, useBranchLog, useProjects, useSessions } from "../lib/queries";
import { askPrompt } from "../lib/askPrompts";
import { reviewTarget, sendReview } from "../lib/review";
import { useUi } from "../lib/store";
import { plural } from "../lib/text";
import { toast } from "../lib/toast";
import { BranchPicker } from "./BranchPicker";
import { Button, IconButton } from "./ui";

/** Where agent tasks go: the worktree's open agent (the newest running agent if the open tab
 * isn't one), else a new tab with the default agent. Texts worki fills in itself are written in
 * the background by the same agent, starting from its conversation. */
export function useAgentTarget(worktreePath: string) {
  const qc = useQueryClient();
  const { data: sessions = [] } = useSessions();
  const { data: projects = [] } = useProjects();
  const { data: agents } = useAgentSettings();
  const activeId = useUi((s) => s.activeSession[worktreePath]);
  const setActive = useUi((s) => s.setActiveSession);
  const writerCommand = useUi((s) => s.writerCommand);
  const open = reviewTarget(
    sessions.filter((s) => s.worktreePath === worktreePath),
    activeId,
  );
  const fallback = agents?.profiles.find((p) => p.id === agents.defaultProfile) ?? agents?.profiles[0];
  const target: { title: string } | undefined = open ?? (fallback && { title: `a new ${fallback.name} tab` });
  const command = writerCommand.trim() || DEFAULT_WRITER_COMMAND;
  const writer: Writer = { fork: open?.id ?? null, command };
  const ask = async (prompt: string) => {
    try {
      if (open) {
        await sendReview(open, prompt);
        setActive(worktreePath, open.id);
      } else if (fallback) {
        const project = projectOfWorktree(projects, worktreePath);
        if (!project) return;
        const chat = canChat(fallback) && useUi.getState().agentView === "chat";
        const info = chat
          ? await api.spawnChatSession(project.id, worktreePath, fallback.id)
          : await api.spawnSession(project.id, worktreePath, fallback.id, 120, 32, null, prompt);
        if (chat) await api.sendChatMessage(info.id, prompt);
        qc.setQueryData<SessionInfo[]>(keys.sessions, (old = []) => [...old.filter((s) => s.id !== info.id), info]);
        setActive(worktreePath, info.id);
      }
    } catch (e) {
      toast(errorMessage(e));
    }
  };
  return { target, ask, writer, writerName: command.split(/\s+/)[0] };
}

export function useRefreshGit(worktreePath: string) {
  const qc = useQueryClient();
  return () =>
    Promise.all(
      [keys.status(worktreePath), ["branchLog", worktreePath], ["branchChanges", worktreePath], keys.pullRequest(worktreePath)].map(
        (queryKey) => qc.invalidateQueries({ queryKey }),
      ),
    );
}

function ago(seconds: number): string {
  const s = Date.now() / 1000 - seconds;
  if (s < 60) return "now";
  if (s < 3600) return `${Math.floor(s / 60)}m`;
  if (s < 86400) return `${Math.floor(s / 3600)}h`;
  return `${Math.floor(s / 86400)}d`;
}

/** A titled block of the changes panel. With `scroll`, its content scrolls below the title
 * when the section has less room than it needs. */
export function Section({
  title,
  aside,
  scroll,
  className,
  children,
}: {
  title: ReactNode;
  aside?: ReactNode;
  scroll?: boolean;
  className?: string;
  children: ReactNode;
}) {
  return (
    <section className={clsx("flex flex-col gap-2.5 border-b border-line px-5 py-4", scroll && "min-h-0", className)}>
      <div className="flex shrink-0 items-center justify-between gap-2">
        <h3 className="truncate fs-panel-sm font-semibold tracking-wide text-faint uppercase">{title}</h3>
        {aside}
      </div>
      {scroll ? <div className="-mx-5 flex min-h-0 flex-col gap-3 overflow-y-auto px-5 pb-0.5">{children}</div> : children}
    </section>
  );
}

/** How the branch stands against its base, and rebasing onto it. */
export function BranchStatus({
  projectId,
  worktreePath,
  branch,
  base,
  ahead,
  behind,
}: {
  projectId: string;
  worktreePath: string;
  branch: string;
  base: string;
  ahead: number;
  behind: number;
}) {
  const qc = useQueryClient();
  const { data: branches = [] } = useBranches(projectId);
  const targets = branches.filter((b) => branchName(b) !== branch);
  const remote = isRemoteBranch(base);
  const [busy, setBusy] = useState(false);
  const [failed, setFailed] = useState<{ files: string[]; problem: string } | null>(null);
  const refresh = useRefreshGit(worktreePath);
  const { target, ask } = useAgentTarget(worktreePath);

  async function retarget(newBase: string) {
    if (newBase !== base) {
      try {
        await api.retargetBranch(worktreePath, branch, newBase);
        setFailed(null);
        await qc.invalidateQueries({ queryKey: keys.worktrees(projectId) });
      } catch (e) {
        toast(`Couldn't change the target branch: ${errorMessage(e)}`);
        return;
      }
    }
    const into = branchName(newBase);
    const pr = qc.getQueryData<PullRequest | null>(keys.pullRequest(worktreePath));
    if (!isRemoteBranch(newBase) || pr?.state !== "OPEN" || pr.base === into) return;
    try {
      await api.setPullRequestBase(worktreePath, pr.number, into);
      toast(`Pull request #${pr.number} now targets origin/${into}`, "info");
    } catch (e) {
      toast(`Couldn't make pull request #${pr.number} merge into ${into}: ${errorMessage(e)}`);
    }
    await qc.invalidateQueries({ queryKey: keys.pullRequest(worktreePath) });
  }

  async function rebase() {
    setBusy(true);
    setFailed(null);
    try {
      if (remote)
        await api.fetchRemote(worktreePath).catch((e) => toast(`Couldn't fetch, rebasing on what's here: ${errorMessage(e)}`));
      const result = await api.updateFromBase(worktreePath, base);
      if (result.kind === "conflicts")
        setFailed({ files: result.files, problem: `conflicts in ${result.files.join(", ")}` });
      else toast(result.kind === "updated" ? `Rebased on ${base}` : `Already up to date with ${base}`, "info");
      await refresh();
    } catch (e) {
      setFailed({ files: [], problem: errorMessage(e).replace(/\.$/, "") });
    } finally {
      setBusy(false);
    }
  }

  return (
    <div className="flex flex-col gap-3 border-b border-line px-5 py-4">
      <div className="flex items-start gap-2">
        <div className="min-w-0 flex-1">
          <div className="truncate font-mono fs-panel">{branch}</div>
          <div className="fs-panel-sm text-muted">
            {ahead === 0 && behind === 0
              ? `Same as ${base}`
              : [ahead > 0 && `${plural(ahead, "commit")} ahead`, behind > 0 && `${behind} behind`]
                  .filter(Boolean)
                  .join(" · ") + ` ${base}`}
          </div>
        </div>
        <Button
          onClick={rebase}
          disabled={busy}
          variant={behind > 0 ? "primary" : "secondary"}
          title={`${remote ? "Fetch, then replay" : "Replay"} this branch's commits on top of ${base}. Uncommitted changes are kept.`}
        >
          <RefreshCw size={12} className={clsx(busy && "animate-spin")} />
          {busy ? "Rebasing…" : "Rebase"}
        </Button>
      </div>
      <div className="flex items-center gap-2" title="Compared with, rebased onto and merged into by a pull request">
        <span className="fs-panel-sm text-muted">Target</span>
        <div className="min-w-0 flex-1">
          <BranchPicker
            value={base}
            branches={targets}
            onChange={retarget}
            disabled={busy}
            quiet
          />
        </div>
      </div>
      {behind > 0 && !failed && (
        <p className="fs-panel-sm text-faint">
          {base} has {plural(behind, "new commit")}. Rebase to build on them before opening a pull request.
        </p>
      )}
      {failed && (
        <div className="flex min-w-0 flex-col gap-2.5 rounded-md bg-warn/10 p-3 fs-panel">
          {failed.files.length ? (
            <>
              <span>
                Rebasing on {base} hit conflicts in {plural(failed.files.length, "file")}, so nothing was changed.
              </span>
              <FileNames files={failed.files} />
            </>
          ) : (
            <span className="break-words">
              Git couldn't rebase on {base}: {failed.problem}. Nothing was changed.
            </span>
          )}
          <Button
            className="self-start"
            disabled={!target}
            title={target && `Ask ${target.title} to do the whole rebase, resolving conflicts on the way`}
            onClick={() => {
              setFailed(null);
              ask(askPrompt("resolveConflicts", { base, problem: failed.problem, files: failed.files.join(", ") }));
            }}
          >
            <Bot size={13} />
            Let agent rebase
          </Button>
        </div>
      )}
    </div>
  );
}

/** File names first, their folders after and cut off when the panel is too narrow. */
function FileNames({ files }: { files: string[] }) {
  return (
    <ul className="flex flex-col gap-0.5">
      {files.map((path) => {
        const slash = path.lastIndexOf("/");
        return (
          <li key={path} className="truncate font-mono fs-panel-sm" title={path}>
            {path.slice(slash + 1)}
            {slash > 0 && <span className="ml-1.5 text-faint">{path.slice(0, slash)}</span>}
          </li>
        );
      })}
    </ul>
  );
}

const OPERATION_NAMES: Record<GitOperation, string> = {
  merge: "merge",
  rebase: "rebase",
  cherryPick: "cherry-pick",
  revert: "revert",
};

/** In place of the commit box while git waits for conflicts to be resolved. */
export function ConflictBox({
  worktreePath,
  files,
  stopped,
}: {
  worktreePath: string;
  files: string[];
  stopped: GitOperation | null;
}) {
  const { target, ask } = useAgentTarget(worktreePath);
  const operation = stopped ? OPERATION_NAMES[stopped] : "git operation";
  return (
    <div className="mx-4 mt-2 mb-4 flex min-w-0 flex-col gap-2.5 rounded-md bg-warn/10 p-3 fs-panel">
      <span>
        The {operation} stopped on conflicts in {plural(files.length, "file")}. Resolve them before committing.
      </span>
      <FileNames files={files} />
      <Button
        className="self-start"
        disabled={!target}
        title={target && `Ask ${target.title} to resolve them and finish the ${operation}`}
        onClick={() => ask(askPrompt("finishConflicts", { operation, files: files.join(", ") }))}
      >
        <Bot size={13} />
        Ask agent to resolve
      </Button>
    </div>
  );
}

function CommitRows({ commits }: { commits: CommitInfo[] }) {
  return (
    <div className="flex flex-col">
      {commits.map((c) => (
        <div key={c.sha} className="flex h-7 items-center gap-2 fs-panel" title={`${c.sha.slice(0, 8)} · ${c.author}`}>
          <GitCommitHorizontal size={12} className="shrink-0 text-faint" />
          <span className="min-w-0 flex-1 truncate">{c.subject}</span>
          <span className="shrink-0 fs-panel-sm text-faint">{ago(c.time)}</span>
        </div>
      ))}
    </div>
  );
}

/** The branch's own commits since it left its base. */
export function BranchCommits({ worktreePath, base }: { worktreePath: string; base: string }) {
  const { data: commits = [] } = useBranchLog(worktreePath, base);
  const open = useUi((s) => s.commitListOpen);
  const setOpen = useUi((s) => s.setCommitListOpen);
  return (
    <Section
      title={`Commits${commits.length ? ` (${commits.length})` : ""}`}
      aside={
        <IconButton label={open ? "Hide commits" : "Show commits"} onClick={() => setOpen(!open)} className="-my-1">
          {open ? <ChevronDown size={13} /> : <ChevronRight size={13} />}
        </IconButton>
      }
      scroll={open}
      className={clsx(open && "max-h-[30%]")}
    >
      {open &&
        (commits.length === 0 ? (
          <p className="fs-panel text-faint">None yet. Commit your work in the Changes tab.</p>
        ) : (
          <CommitRows commits={commits} />
        ))}
    </Section>
  );
}
