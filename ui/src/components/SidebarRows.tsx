import { useQueryClient } from "@tanstack/react-query";
import { canReveal, openUrl, revealItemInDir } from "../lib/native";
import clsx from "clsx";
import {
  BellRing,
  ChevronRight,
  CircleCheck,
  CircleX,
  Clock,
  Folder,
  FolderOpen,
  GitBranch,
  GitPullRequest,
  House,
  LoaderCircle,
  MessageSquare,
  Pencil,
  RefreshCw,
  X,
} from "lucide-react";
import { type ReactNode, useEffect, useRef, useState } from "react";

import {
  api,
  errorMessage,
  isGit,
  type OpenPullRequest,
  type Project,
  projectOfWorktree,
  type PullRequest,
  runNeedsYou,
  type Worktree,
  worktreeLabel,
} from "../lib/api";
import { useWorktreeComments } from "../lib/review";
import { keys, useOpenPullRequests, usePullRequest, useSessions, useWorkflowRuns, useWorktreeStatus } from "../lib/queries";
import { lastStep, useWorktreeActivity } from "../lib/activities";
import { type DialogState, useUi } from "../lib/store";
import { plural } from "../lib/text";
import { toast } from "../lib/toast";
import { ActivityDot, summarize } from "./ActivityDot";
import { PrStateIcon } from "./PrSection";
import { Hint, IconButton } from "./ui";
import { ContextMenu } from "./Menu";
import { worktreeActions } from "./worktreeActions";
import { platform } from "../lib/platform";

/** Pull requests with a worktree show as one; the others are greyed out until clicked. */
function PullRequestSection({
  id,
  title,
  project,
  worktrees,
  prs,
}: {
  id: string;
  title: string;
  project: Project;
  worktrees: Worktree[];
  prs: OpenPullRequest[];
}) {
  const key = `${project.id}:${id}`;
  const collapsed = useUi((s) => !!s.collapsed[key]);
  const toggle = useUi((s) => s.toggleCollapsed);
  const select = useUi((s) => s.select);
  const opening = useRef(new Set<string>());

  useEffect(() => {
    for (const branch of opening.current) {
      const worktree = worktrees.find((w) => !w.isMain && w.branch === branch);
      if (!worktree) continue;
      opening.current.delete(branch);
      select(project.id, worktree.path);
    }
  }, [worktrees]);

  if (prs.length === 0) return null;
  return (
    <>
      <SectionHeader open={!collapsed} onToggle={() => toggle(key)} action={<RefreshPullRequests projectId={project.id} />}>
        {title} ({prs.length})
      </SectionHeader>
      {!collapsed &&
        prs.map((pr) => {
          const worktree = worktrees.find((w) => !w.isMain && w.branch === pr.branch);
          return worktree ? (
            <WorktreeRow key={pr.number} project={project} worktree={worktree} openPr={pr} />
          ) : (
            <OpenPullRequestRow key={pr.number} project={project} pr={pr} opening={opening.current} />
          );
        })}
    </>
  );
}

/** The project's open pull requests, when the sidebar lists them. */
export function useShownPullRequests(project: Project): OpenPullRequest[] {
  const enabled = useUi((s) => s.showPullRequests) && isGit(project);
  const onlyRequestedReviews = useUi((s) => s.onlyRequestedReviews);
  const { data = [] } = useOpenPullRequests(project.id, onlyRequestedReviews, enabled);
  return enabled ? data : [];
}

export function PullRequestSections({ prs, ...rest }: { project: Project; worktrees: Worktree[]; prs: OpenPullRequest[] }) {
  return (
    <>
      <PullRequestSection id="mine" title="My pull requests" prs={prs.filter((pr) => pr.authored)} {...rest} />
      <PullRequestSection id="reviewing" title="Reviewing" prs={prs.filter((pr) => !pr.authored)} {...rest} />
    </>
  );
}

function RefreshPullRequests({ projectId }: { projectId: string }) {
  const onlyRequestedReviews = useUi((s) => s.onlyRequestedReviews);
  const { refetch, isFetching } = useOpenPullRequests(projectId, onlyRequestedReviews, true);
  const refresh = () =>
    refetch().then(({ error }) => error && toast(`Couldn't load pull requests: ${errorMessage(error)}`));
  return (
    <IconButton
      label="Refresh pull requests"
      onClick={refresh}
      disabled={isFetching}
      className={clsx("size-5", !isFetching && "opacity-0 group-hover/section:opacity-100 pointer-coarse:opacity-100")}
    >
      <RefreshCw size={11} className={clsx(isFetching && "animate-spin")} />
    </IconButton>
  );
}

function OpenPullRequestRow({ project, pr, opening }: { project: Project; pr: OpenPullRequest; opening: Set<string> }) {
  const qc = useQueryClient();
  const select = useUi((s) => s.select);
  const [creating, setCreating] = useState(false);

  async function create() {
    setCreating(true);
    opening.add(pr.branch);
    try {
      const res = await api.createPrWorktree(project.id, { number: pr.number, branch: pr.branch, base: pr.base });
      await qc.invalidateQueries({ queryKey: keys.worktrees(project.id) });
      qc.invalidateQueries({ queryKey: keys.branches(project.id) });
      if (opening.delete(pr.branch)) select(project.id, res.worktree.path);
      if (res.setupError) toast(`Worktree ${pr.branch} was created, but its setup script failed. See Activity for its output.`);
    } catch (e) {
      opening.delete(pr.branch);
      toast(`Couldn't create a worktree for #${pr.number}: ${errorMessage(e)}`);
    } finally {
      setCreating(false);
    }
  }

  return (
    <div
      title={`${pr.title}${pr.authored ? "" : ` by ${pr.author}`}\nNo worktree yet: Check out creates one on ${pr.branch}`}
      className={clsx(
        "group/pr flex h-7 cursor-default items-center gap-2 rounded-md pr-1 pl-7 text-faint hover:bg-hover hover:text-muted pointer-coarse:h-12 max-md:pr-3 max-md:pl-3.5",
        creating && "opacity-70",
      )}
    >
      {creating ? (
        <LoaderCircle size={13} className="shrink-0 animate-spin" />
      ) : (
        <GitPullRequest size={13} className="shrink-0" />
      )}
      <span className="min-w-0 flex-1 truncate">{pr.title}</span>
      {!creating && (
        <button
          onClick={create}
          className="hidden h-5 shrink-0 items-center rounded px-1.5 fs-sidebar-xs font-medium text-fg ring-1 ring-line group-hover/pr:flex hover:bg-selected pointer-coarse:flex pointer-coarse:h-9 pointer-coarse:px-3"
        >
          Check out
        </button>
      )}
      {pr.approved && (
        <span className={clsx("flex shrink-0", !creating && "group-hover/pr:hidden")}>
          <ApprovedMark />
        </span>
      )}
      <PrNumberLink pr={pr} />
    </div>
  );
}

function ApprovedMark() {
  return (
    <Hint title="Approved" className="text-added">
      <CircleCheck size={12} />
    </Hint>
  );
}

function PrNumberLink({ pr }: { pr: OpenPullRequest }) {
  return (
    <button
      onClick={(e) => {
        e.stopPropagation();
        openUrl(pr.url).catch((err) => toast(`Couldn't open ${pr.url}: ${errorMessage(err)}`));
      }}
      title={`Open #${pr.number} on GitHub`}
      className="shrink-0 rounded px-0.5 fs-sidebar-xs text-faint hover:text-accent hover:underline"
    >
      #{pr.number}
    </button>
  );
}

export function useWorktreeSummary(project: Project, worktree: Worktree) {
  const git = isGit(project);
  const { data: status } = useWorktreeStatus(git ? worktree.path : null, 30_000);
  const { data: sessions = [] } = useSessions();
  const { data: pr } = usePullRequest(worktree.path, git && !worktree.isMain && !!worktree.branch);
  const comments = useWorktreeComments(worktree.path).length;
  const busy = useWorktreeActivity(worktree.path);
  const mine = sessions.filter((s) => s.worktreePath === worktree.path);
  return { pr, comments, busy, mine, dirty: status?.changedFiles.length ?? 0, activity: summarize(mine) };
}

export function WorktreeRow({
  project,
  worktree,
  openPr,
  indent,
}: {
  project: Project;
  worktree: Worktree;
  openPr?: OpenPullRequest;
  indent?: boolean;
}) {
  const selected = useUi((s) => !s.showJobs && !s.page && s.selectedWorktreePath === worktree.path);
  const select = useUi((s) => s.select);
  const openDialog = useUi((s) => s.openDialog);
  const qc = useQueryClient();
  const git = isGit(project);
  const { pr, comments, busy, mine, dirty, activity } = useWorktreeSummary(project, worktree);
  const [menuAt, setMenuAt] = useState<{ x: number; y: number } | null>(null);

  const waitingOn = mine.find((s) => s.state.kind === "running" && s.activity === "waiting");
  const prTitle = openPr?.title ?? pr?.title;

  const badge =
    pr && checksFailed(pr) ? (
      <Hint title={`${plural(pr.checksFailed, "check")} failed on #${pr.number}`} className="text-removed">
        <CircleX size={12} />
      </Hint>
    ) : busy ? (
      <Hint title={`${busy.title}: ${lastStep(busy) ?? "working…"}`} className="text-muted">
        <LoaderCircle size={12} className="animate-spin" />
      </Hint>
    ) : dirty > 0 ? (
      <Hint title={plural(dirty, "uncommitted file")} className="text-warn">
        <Pencil size={11} />
      </Hint>
    ) : comments > 0 ? (
      <span
        className="flex items-center gap-0.5 fs-sidebar-xs text-accent"
        title={`${plural(comments, "local comment")} not sent yet`}
      >
        <MessageSquare size={11} />
        {comments}
      </span>
    ) : openPr?.approved ? (
      <ApprovedMark />
    ) : null;

  return (
    <div
      onClick={() => {
        select(project.id, worktree.path);
        qc.invalidateQueries({ queryKey: keys.status(worktree.path) });
      }}
      onContextMenu={(e) => {
        e.preventDefault();
        setMenuAt({ x: e.clientX, y: e.clientY });
      }}
      title={prTitle ? `${prTitle}\n${worktree.path}` : worktree.path}
      data-open={menuAt ? "" : undefined}
      className={clsx(
        "group/row flex h-7 items-center gap-2 rounded-md pr-1",
        indent ? "pl-11" : "pl-7",
        selected ? "bg-selected" : "hover:bg-hover",
      )}
    >
      <WorktreeIcon worktree={worktree} pr={pr} git={git} />
      <span className={clsx("min-w-0 flex-1 truncate", worktree.prunable && "text-faint line-through")}>
        {worktreeLabel(worktree)}
      </span>
      <span className="flex shrink-0 items-center gap-2">{badge}</span>
      {activity && (
        <ActivityDot
          state={activity}
          title={waitingOn ? `${waitingOn.title} is waiting${waitingOn.attention ? `: ${waitingOn.attention}` : ""}` : undefined}
        />
      )}
      {openPr && <PrNumberLink pr={openPr} />}
      {menuAt && (
        <ContextMenu at={menuAt} items={worktreeActions(project, worktree, openDialog)} onClose={() => setMenuAt(null)} />
      )}
    </div>
  );
}

export function projectActions(
  project: Project,
  openDialog: (d: DialogState) => void,
  fetch: () => void,
  fetching: boolean,
) {
  return [
    ...(isGit(project) && !fetching ? [{ label: "Fetch from remote", icon: <RefreshCw size={13} />, onSelect: fetch }] : []),
    ...(project.remote || !canReveal()
      ? []
      : [{ label: platform.revealLabel, icon: <FolderOpen size={13} />, onSelect: () => revealItemInDir(project.repoPath) }]),
    { label: "Schedule job…", icon: <Clock size={13} />, onSelect: () => openDialog({ kind: "job", jobId: null, projectId: project.id }) },
  ];
}

export function SectionHeader({
  open,
  onToggle,
  action,
  children,
}: {
  open: boolean;
  onToggle: () => void;
  action: ReactNode;
  children: ReactNode;
}) {
  return (
    <div className="group/section mt-3 flex items-center pr-1 pb-1">
      <button
        onClick={onToggle}
        className="flex flex-1 items-center gap-1 pl-3.5 text-left fs-sidebar-xs font-semibold tracking-wide text-faint uppercase hover:text-muted"
      >
        <ChevronRight size={11} className={clsx("shrink-0 transition-transform", open && "rotate-90")} />
        {children}
      </button>
      {action}
    </div>
  );
}

/** The main checkout's house, the pull request's state, or a plain branch. */
export function WorktreeIcon({
  worktree,
  pr,
  git,
  size = 13,
}: {
  worktree: Worktree;
  pr: PullRequest | null | undefined;
  git: boolean;
  size?: number;
}) {
  if (!git) {
    return (
      <Hint title="The project folder itself" className="text-faint">
        <Folder size={size} />
      </Hint>
    );
  }
  if (worktree.isMain) {
    return (
      <Hint title="Main checkout: the repository folder itself" className="text-faint">
        <House size={size} />
      </Hint>
    );
  }
  if (!pr) {
    return (
      <Hint title={`Worktree on branch ${worktree.branch ?? "(detached)"}, no pull request yet`} className="text-faint">
        <GitBranch size={size} />
      </Hint>
    );
  }
  return (
    <Hint title={`Pull request #${pr.number} ${prStateLabel(pr)}: ${pr.title}`}>
      <PrStateIcon pr={pr} size={size} />
    </Hint>
  );
}

/** Agents waiting for an answer, across all projects, so none of them sits unnoticed. */
export function NeedsYou({ projects, shown }: { projects: Project[]; shown: Project[] }) {
  const { data: sessions = [] } = useSessions();
  const select = useUi((s) => s.select);
  const setActive = useUi((s) => s.setActiveSession);

  const { data: runs = [] } = useWorkflowRuns();
  const openPage = useUi((s) => s.openPage);
  const qc = useQueryClient();
  const isShown = (projectId: string) => !projects.some((p) => p.id === projectId) || shown.some((p) => p.id === projectId);

  const waiting = sessions
    .filter((s) => s.state.kind === "running" && s.activity === "waiting")
    .map((s) => ({ s, project: projectOfWorktree(projects, s.worktreePath) }))
    .filter(({ project }) => !project || shown.includes(project));
  const waitingRuns = runs.filter((r) => runNeedsYou(r) && isShown(r.projectId));
  if (waiting.length === 0 && waitingRuns.length === 0) return null;
  return (
    <div className="mb-2 rounded-lg bg-warn/8 p-1">
      <div
        className="flex items-center gap-1.5 px-2 pt-1 pb-1 fs-sidebar-xs font-semibold tracking-wide text-warn uppercase"
        title="Agents waiting for an answer, across all projects"
      >
        <BellRing size={11} />
        Needs you
      </div>
      {waiting.map(({ s, project }) => (
        <div key={s.id} className="group/need flex items-start rounded-md hover:bg-hover">
          <button
            onClick={() => {
              if (project) select(project.id, s.worktreePath);
              setActive(s.worktreePath, s.id);
            }}
            title={s.attention ?? `${s.title} is waiting for you`}
            className="flex min-w-0 flex-1 flex-col px-2 py-1 text-left"
          >
            <span className="flex min-w-0 items-center gap-1.5 fs-sidebar">
              <span className="truncate">
                {s.title} <span className="text-faint">· {s.worktreePath.split("/").pop()}</span>
              </span>
            </span>
            {s.attention && <span className="truncate fs-sidebar-xs text-muted">{s.attention}</span>}
          </button>
          <IconButton
            label="Skip for now: hides this without answering"
            onClick={() => api.dismissAttention(s.id).catch(() => {})}
            className="mt-1 mr-1 size-5 opacity-0 group-hover/need:opacity-100 pointer-coarse:opacity-100"
          >
            <X size={12} />
          </IconButton>
        </div>
      ))}
      {waitingRuns.map((run) => (
        <div key={run.id} className="group/need flex items-start rounded-md hover:bg-hover">
          <button
            onClick={() => openPage("workflows")}
            title={run.message ?? `${run.plan.name} is waiting for you`}
            className="flex min-w-0 flex-1 flex-col px-2 py-1 text-left"
          >
            <span className="truncate fs-sidebar">
              {run.plan.name} <span className="text-faint">· {run.status === "failed" ? "failed" : "workflow"}</span>
            </span>
            {run.message && <span className="truncate fs-sidebar-xs text-muted">{run.message}</span>}
          </button>
          {run.status === "failed" && (
            <IconButton
              label="Dismiss"
              onClick={() =>
                api
                  .dismissWorkflowRun(run.id)
                  .then(() => qc.invalidateQueries({ queryKey: keys.workflowRuns }))
                  .catch(() => {})
              }
              className="mt-1 mr-1 size-5 opacity-0 group-hover/need:opacity-100 pointer-coarse:opacity-100"
            >
              <X size={12} />
            </IconButton>
          )}
        </div>
      ))}
    </div>
  );
}

export const checksFailed = (pr: PullRequest) => pr.state === "OPEN" && pr.checksFailed > 0;

export function prStateLabel(pr: PullRequest) {
  if (pr.state === "MERGED") return "merged";
  if (pr.state === "CLOSED") return "closed";
  return pr.isDraft ? "draft" : "open";
}
