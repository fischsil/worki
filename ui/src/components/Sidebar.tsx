import { useQueryClient } from "@tanstack/react-query";
import { openUrl, revealItemInDir } from "../lib/native";
import clsx from "clsx";
import {
  ArrowDownToLine,
  BellRing,
  CircleCheck,
  CircleX,
  Coffee,
  ChevronRight,
  Clock,
  X,
  MessageSquare,
  Folder,
  FolderGit2,
  FolderOpen,
  GitBranch,
  GitBranchPlus,
  GitPullRequest,
  House,
  ListFilter,
  LoaderCircle,
  MoreHorizontal,
  Pencil,
  Plus,
  RefreshCw,
  Server,
  Settings,
  Settings2,
} from "lucide-react";
import { type ReactNode, useEffect, useMemo, useRef, useState } from "react";

import {
  type AccountAgent,
  accountsOf,
  agentTitle,
  api,
  builtInAgents,
  errorMessage,
  type JobOverview,
  type OpenPullRequest,
  type Project,
  projectAccounts,
  projectOfWorktree,
  type PullRequest,
  type Worktree,
  isGit,
  worktreeLabel,
} from "../lib/api";
import { isJobWorktree, jobDot, jobStatusText, needsUserCount, runningJobCount } from "../lib/jobs";
import { useWorktreeComments } from "../lib/review";
import {
  keys,
  useAddProject,
  useAgentSettings,
  useFetchingProject,
  useFetchProject,
  useIsolationSettings,
  useJobs,
  useOpenPullRequests,
  useProjects,
  usePullRequest,
  useReorderProjects,
  useSessions,
  useWorktrees,
  useWorktreeStatus,
} from "../lib/queries";
import { lastStep, useWorktreeActivity } from "../lib/activities";
import { useKeepAwake } from "../lib/awake";
import { type DialogState, useUi } from "../lib/store";
import { plural } from "../lib/text";
import { toast } from "../lib/toast";
import { installUpdate, useUpdates } from "../lib/updates";
import { ActivityDot, summarize } from "./ActivityDot";
import { accountName } from "./Accounts";
import { ActivityButton } from "./ActivityPanel";
import { AgentIcon } from "./AgentIcon";
import { PrStateIcon } from "./BranchPanel";
import { ResizeHandle } from "./ResizeHandle";
import { ContextMenu, ErrorText, Hint, IconButton, Menu } from "./ui";
import { worktreeActions } from "./worktreeActions";
import { kbd, platform } from "../lib/platform";

/** `fill`: the full width of the phone layout's Projects tab, with no resize handle. */
export function Sidebar({ fill = false }: { fill?: boolean }) {
  const { data: allProjects = [] } = useProjects();
  const filter = useAccountFilter(allProjects);
  const projects = filter.visible;
  const { navRef, dragging, drop, dragProps } = useProjectReorder(projects, allProjects);
  const addProject = useAddProject();
  const openDialog = useUi((s) => s.openDialog);
  const width = useUi((s) => s.panelWidths.sidebar);
  const rounded = useUi((s) => s.rounded);

  return (
    <aside
      className={clsx("fs-sidebar relative flex h-full shrink-0 flex-col bg-sidebar", fill && "w-full")}
      style={fill ? undefined : { width }}
    >
      {fill ? (
        <div className="pt-safe shrink-0" />
      ) : (
        <>
          <ResizeHandle panel="sidebar" edge="right" />
          <div data-tauri-drag-region className="h-13 shrink-0" />
        </>
      )}
      <div className="flex items-center justify-between px-3 pb-1">
        <span className="fs-sidebar-xs font-semibold tracking-wide text-faint uppercase">Projects</span>
        <div className="flex items-center">
          {filter.hasAccounts && (
            <Menu
              trigger={(toggle) => (
                <IconButton
                  label={filter.label ? `Showing projects on ${filter.label}` : "Filter by account"}
                  onClick={toggle}
                >
                  <ListFilter size={14} className={clsx(filter.label && "text-accent")} />
                </IconButton>
              )}
              items={filter.items}
            />
          )}
          <Menu
            trigger={(toggle) => (
              <IconButton label="Add project" onClick={toggle}>
                <Plus size={15} />
              </IconButton>
            )}
            items={[
              { label: "Add local repository or folder…", icon: <FolderGit2 size={13} />, onSelect: () => addProject.mutate() },
              {
                label: "Add remote repository or folder (SSH)…",
                icon: <Server size={13} />,
                onSelect: () => openDialog({ kind: "addRemoteProject" }),
              },
            ]}
          />
        </div>
      </div>
      {addProject.error && (
        <div className="px-3 pb-2">
          <ErrorText>{String(addProject.error)}</ErrorText>
        </div>
      )}
      <nav ref={navRef} className="flex-1 overflow-y-auto px-2 pb-3">
        <JobsEntry />
        <NeedsYou projects={allProjects} shown={projects} />
        {projects.map((p, i) => (
          <ProjectNode
            key={p.id}
            project={p}
            dragging={dragging === p.id}
            dropBefore={drop === i}
            dropAfter={drop === projects.length && i === projects.length - 1}
            dragProps={dragProps(p.id)}
          />
        ))}
        {projects.length === 0 && (
          <p className="px-2 py-4 fs-sidebar-xs leading-relaxed text-faint">
            {allProjects.length === 0
              ? "No projects yet. Add a git repository to start managing its worktrees."
              : "No projects use this account."}
          </p>
        )}
      </nav>
      {!rounded && !fill && <StatusBar />}
    </aside>
  );
}

export function StatusBar({ fullWidth = false }: { fullWidth?: boolean }) {
  const openDialog = useUi((s) => s.openDialog);
  return (
    <div
      className={clsx(
        "fs-sidebar relative flex shrink-0 items-center border-t border-line bg-sidebar px-2",
        fullWidth ? "py-0.5" : "py-1.5",
      )}
    >
      <button
        onClick={() => openDialog({ kind: "settings", tab: "general" })}
        title={kbd("Settings (⌘,)")}
        className="flex h-7 items-center gap-2 rounded-md px-2 text-muted hover:bg-hover hover:text-fg"
      >
        <Settings size={14} />
        Settings
      </button>
      <KeepAwakeButton />
      {fullWidth ? (
        <div className="ml-auto flex min-w-0 items-center gap-1">
          <UpdateButton />
          <ActivityButton fromRight />
        </div>
      ) : (
        <>
          <ActivityButton />
          <UpdateButton />
        </>
      )}
    </div>
  );
}

/** An account and the project's agents that sign in with it. */
type AccountUse = { name: string; agents: AccountAgent[] };

/** The accounts the project's agents sign in with, agents on the same account together. */
function useProjectAccounts(project: Project): AccountUse[] {
  const { data: agents } = useAgentSettings();
  const { data: isolation } = useIsolationSettings();
  if (!agents || !isolation) return [];
  const groups = new Map<string, AccountUse>();
  for (const { agent, account } of projectAccounts(project, agents, isolation)) {
    const key = account.email ?? account.id;
    if (!groups.has(key)) groups.set(key, { name: accountName(agents.accounts, account), agents: [] });
    groups.get(key)!.agents.push(agent);
  }
  return [...groups.values()];
}

function ProjectCard({ path, accounts }: { path: string; accounts: AccountUse[] }) {
  return (
    <div className="pointer-events-none absolute top-full right-1 left-6 z-30 hidden flex-col gap-0.5 rounded-md border border-line bg-elevated px-2 py-1 fs-sidebar-xs text-muted shadow-lg group-hover:flex group-has-[[data-open]]:hidden">
      <span className="break-all">{path}</span>
      {accounts.length > 0 && (
        <span className="flex flex-wrap gap-x-3">
          {accounts.map(({ name, agents }) => (
            <span key={agents[0]} className="flex max-w-full min-w-0 items-center gap-1">
              <span className="flex shrink-0 gap-0.5">
                {agents.map((a) => (
                  <AgentIcon key={a} command={a} size={13} />
                ))}
              </span>
              <span className="truncate">{name}</span>
            </span>
          ))}
        </span>
      )}
    </div>
  );
}

/** The filter's value for projects whose agents use no account. */
const NO_ACCOUNT = "";

/** The projects the sidebar's account filter lets through, with the filter's menu items. */
function useAccountFilter(projects: Project[]) {
  const { data: agents } = useAgentSettings();
  const { data: isolation } = useIsolationSettings();
  const filter = useUi((s) => s.accountFilter);
  const setFilter = useUi((s) => s.setAccountFilter);
  const accounts = agents?.accounts ?? [];
  if (!agents || !isolation || accounts.length === 0) {
    return { visible: projects, label: null, items: [], hasAccounts: false };
  }
  const accountsOfProject = new Map(
    projects.map((p) => [p, projectAccounts(p, agents, isolation).map((a) => a.account.id)] as const),
  );
  const matches = (p: Project, value: string) => {
    const ids = accountsOfProject.get(p)!;
    return value === NO_ACCOUNT ? ids.length === 0 : ids.includes(value);
  };
  const known = filter === NO_ACCOUNT || accounts.some((a) => a.id === filter);
  const selected = known ? filter : null;
  const visible = selected === null ? projects : projects.filter((p) => matches(p, selected));
  const choice = (value: string | null, label: string, icon?: React.ReactNode) => ({
    key: value ?? "all",
    label,
    icon,
    checked: selected === value,
    onSelect: () => setFilter(value),
  });
  const items = [
    choice(null, "All projects"),
    ...builtInAgents()
      .flatMap(({ executable }) => accountsOf(agents, executable))
      .map((a) => choice(a.id, accountName(accounts, a), <AgentIcon command={a.agent} size={15} />)),
    ...(projects.some((p) => matches(p, NO_ACCOUNT)) ? [choice(NO_ACCOUNT, "Without account")] : []),
  ];
  const account = accounts.find((a) => a.id === selected);
  const label = account
    ? `${agentTitle(account.agent)}: ${accountName(accounts, account)}`
    : selected === NO_ACCOUNT
      ? "Without account"
      : null;
  return { visible, label, items, hasAccounts: true };
}

/** Reorders the shown `projects` by dragging; projects the filter hides keep their places in `all`. */
function useProjectReorder(projects: Project[], all: Project[]) {
  const reorder = useReorderProjects();
  const [dragging, setDragging] = useState<string | null>(null);
  const [drop, setDrop] = useState<number | null>(null);
  const endedDrag = useRef(false);
  const navRef = useRef<HTMLElement>(null);

  function startDrag(e: React.PointerEvent<HTMLElement>, id: string) {
    const nav = navRef.current;
    if (e.button !== 0 || !nav) return;
    const header = e.currentTarget;
    const { pointerId, clientY: startY } = e;
    const from = projects.findIndex((p) => p.id === id);
    let middles: number[] | null = null;
    let at: number | null = null;
    endedDrag.current = false;

    const move = (ev: PointerEvent) => {
      if (!middles) {
        if (Math.abs(ev.clientY - startY) < 4) return;
        header.setPointerCapture(pointerId);
        middles = [...nav.querySelectorAll<HTMLElement>("[data-project]")].map((n) => {
          const rect = n.getBoundingClientRect();
          return rect.top + rect.height / 2 + nav.scrollTop;
        });
        setDragging(id);
        document.body.style.cursor = "grabbing";
      }
      const y = ev.clientY + nav.scrollTop;
      const below = middles.findIndex((m) => y < m);
      const index = below === -1 ? middles.length : below;
      at = index === from || index === from + 1 ? null : index;
      setDrop(at);
    };

    const end = (ev: PointerEvent) => {
      window.removeEventListener("pointermove", move);
      window.removeEventListener("pointerup", end);
      window.removeEventListener("pointercancel", end);
      if (!middles) return;
      endedDrag.current = true;
      document.body.style.cursor = "";
      setDragging(null);
      setDrop(null);
      if (ev.type !== "pointerup" || at === null) return;
      const reordered = projects.map((p) => p.id);
      reordered.splice(from, 1);
      reordered.splice(at > from ? at - 1 : at, 0, id);
      let i = 0;
      reorder.mutate(all.map((p) => (projects.includes(p) ? reordered[i++] : p.id)));
    };

    window.addEventListener("pointermove", move);
    window.addEventListener("pointerup", end);
    window.addEventListener("pointercancel", end);
  }

  const dragProps = (id: string) => ({
    onPointerDown: (e: React.PointerEvent<HTMLElement>) => startDrag(e, id),
    onClickCapture: (e: React.MouseEvent) => {
      if (endedDrag.current) e.stopPropagation();
      endedDrag.current = false;
    },
  });

  return { navRef, dragging, drop, dragProps };
}

function DropLine({ className }: { className: string }) {
  return <div className={clsx("pointer-events-none absolute inset-x-1 z-10 h-0.5 rounded-full bg-removed", className)} />;
}

function ProjectNode({
  project,
  dragging,
  dropBefore,
  dropAfter,
  dragProps,
}: {
  project: Project;
  dragging: boolean;
  dropBefore: boolean;
  dropAfter: boolean;
  dragProps: React.HTMLAttributes<HTMLDivElement>;
}) {
  const collapsed = useUi((s) => !!s.collapsed[project.id]);
  const toggle = useUi((s) => s.toggleCollapsed);
  const openDialog = useUi((s) => s.openDialog);
  const { data: worktrees = [], error } = useWorktrees(project.id);
  const accounts = useProjectAccounts(project);
  const showPullRequests = useUi((s) => s.showPullRequests);
  const onlyRequestedReviews = useUi((s) => s.onlyRequestedReviews);
  const git = isGit(project);
  const showPrs = showPullRequests && git;
  const { data: prs = [] } = useOpenPullRequests(project.id, onlyRequestedReviews, showPrs);
  const openPrs = showPrs ? prs : [];
  const prBranches = new Set(openPrs.map((pr) => pr.branch));
  const { data: allJobs = [] } = useJobs();
  const jobs = useMemo(() => allJobs.filter((j) => j.projectId === project.id), [allJobs, project.id]);
  const jobOf = useMemo(() => {
    const owner = new Map<string, string>();
    for (const w of worktrees) {
      const job = !w.isMain && jobs.find((j) => isJobWorktree(j, w.path, w.branch));
      if (job) owner.set(w.path, job.id);
    }
    return owner;
  }, [jobs, worktrees]);
  const unassigned = worktrees.filter(
    (w) => w.isMain || ((!w.branch || !prBranches.has(w.branch)) && !jobOf.has(w.path)),
  );
  const fetchProject = useFetchProject();
  const fetching = useFetchingProject(project.id);
  const select = useUi((s) => s.select);
  const folder = worktrees.find((w) => w.isMain);
  const folderSelected = useUi((s) => !git && !s.showJobs && !!folder && s.selectedWorktreePath === folder.path);

  return (
    <div data-project={project.id} className={clsx("relative mb-4", dragging && "opacity-50")}>
      {dropBefore && <DropLine className="-top-2" />}
      {dropAfter && <DropLine className="-bottom-2" />}
      <div
        {...dragProps}
        className={clsx(
          "group relative flex h-7 items-center gap-1 rounded-md pr-1 pl-1 select-none",
          folderSelected ? "bg-selected" : "hover:bg-hover",
        )}
      >
        <ProjectCard
          path={project.remote ? `${project.remote.host}:${project.repoPath}` : project.repoPath}
          accounts={accounts}
        />
        <button
          className="flex min-w-0 flex-1 items-center gap-1"
          onClick={() => (git ? toggle(project.id) : folder && select(project.id, folder.path))}
        >
          {git ? (
            <ChevronRight size={13} className={clsx("shrink-0 text-faint transition-transform", !collapsed && "rotate-90")} />
          ) : (
            <span className="w-[13px] shrink-0" />
          )}
          {project.remote ? (
            <Hint title={`Remote ${git ? "repository" : "folder"} on ${project.remote.host}`} className="text-muted">
              <Server size={14} />
            </Hint>
          ) : !git ? (
            <Hint title={`Folder on this ${platform.host}, without git`} className="text-muted">
              <Folder size={14} />
            </Hint>
          ) : (
            <Hint title={`Repository on this ${platform.host}`} className="text-muted">
              <FolderGit2 size={14} />
            </Hint>
          )}
          <span className="min-w-0 truncate font-semibold">{project.name}</span>
        </button>
        {!git && folder && <FolderActivity path={folder.path} />}
        {fetching && (
          <Hint title={`Fetching ${project.name}…`} className="text-faint">
            <RefreshCw size={12} className="animate-spin" />
          </Hint>
        )}
        <div className="flex opacity-0 group-hover:opacity-100 pointer-coarse:opacity-100 has-[[data-open]]:opacity-100">
          {git && (
            <IconButton label={kbd("New worktree (⌘⇧N)")} onClick={() => openDialog({ kind: "newWorktree", projectId: project.id })}>
              <Plus size={14} />
            </IconButton>
          )}
          <Menu
            trigger={(toggle) => (
              <IconButton label="Project actions" onClick={toggle}>
                <MoreHorizontal size={14} />
              </IconButton>
            )}
            items={projectActions(project, openDialog, () => fetchProject.mutate(project), fetching)}
          />
        </div>
      </div>
      {(!git || !collapsed) && (
        <div className={clsx("flex flex-col gap-0.5", git && "mt-1")}>
          {error && <p className="px-7 py-1 fs-sidebar-xs text-removed">{String(error)}</p>}
          {git && (
            <>
              {unassigned.map((wt) => (
                <WorktreeRow key={wt.path} project={project} worktree={wt} />
              ))}
              <button
                onClick={() => openDialog({ kind: "newWorktree", projectId: project.id })}
                className="flex h-7 items-center gap-2 rounded-md pl-7 text-left text-muted hover:bg-hover hover:text-fg"
              >
                <Plus size={13} />
                New worktree
              </button>
            </>
          )}
          <JobsSection project={project} jobs={jobs} worktrees={worktrees} jobOf={jobOf} />
          <PullRequestSection
            id="mine"
            title="My pull requests"
            project={project}
            worktrees={worktrees}
            prs={openPrs.filter((pr) => pr.authored)}
          />
          <PullRequestSection
            id="reviewing"
            title="Reviewing"
            project={project}
            worktrees={worktrees}
            prs={openPrs.filter((pr) => !pr.authored)}
          />
        </div>
      )}
    </div>
  );
}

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
        "group/pr flex h-7 cursor-default items-center gap-2 rounded-md pr-1 pl-7 text-faint hover:bg-hover hover:text-muted",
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
          className="hidden h-5 shrink-0 items-center rounded px-1.5 fs-sidebar-xs font-medium text-fg ring-1 ring-line group-hover/pr:flex hover:bg-selected pointer-coarse:flex"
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

function WorktreeRow({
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
  const selected = useUi((s) => !s.showJobs && s.selectedWorktreePath === worktree.path);
  const select = useUi((s) => s.select);
  const openDialog = useUi((s) => s.openDialog);
  const qc = useQueryClient();
  const git = isGit(project);
  const { data: status } = useWorktreeStatus(git ? worktree.path : null, 30_000);
  const { data: sessions = [] } = useSessions();
  const { data: pr } = usePullRequest(worktree.path, git && !worktree.isMain && !!worktree.branch);
  const comments = useWorktreeComments(worktree.path).length;
  const busy = useWorktreeActivity(worktree.path);
  const [menuAt, setMenuAt] = useState<{ x: number; y: number } | null>(null);

  const dirty = status?.changedFiles.length ?? 0;
  const mine = sessions.filter((s) => s.worktreePath === worktree.path);
  const activity = summarize(mine);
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
      {activity && activity !== "exited" && (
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

function projectActions(
  project: Project,
  openDialog: (d: DialogState) => void,
  fetch: () => void,
  fetching: boolean,
) {
  return [
    ...(isGit(project)
      ? [
          { label: "New worktree…", icon: <GitBranchPlus size={13} />, detail: kbd("⌘⇧N"), onSelect: () => openDialog({ kind: "newWorktree", projectId: project.id }) },
          ...(fetching ? [] : [{ label: "Fetch from remote", icon: <RefreshCw size={13} />, onSelect: fetch }]),
        ]
      : []),
    ...(project.remote
      ? []
      : [{ label: platform.revealLabel, icon: <FolderOpen size={13} />, onSelect: () => revealItemInDir(project.repoPath) }]),
    { label: "Schedule job…", icon: <Clock size={13} />, onSelect: () => openDialog({ kind: "job", jobId: null, projectId: project.id }) },
    { label: "Project settings…", icon: <Settings2 size={13} />, onSelect: () => openDialog({ kind: "projectSettings", projectId: project.id }) },
  ];
}

function SectionHeader({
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

function FolderActivity({ path }: { path: string }) {
  const { data: sessions = [] } = useSessions();
  const state = summarize(sessions.filter((s) => s.worktreePath === path));
  return state && state !== "exited" ? <ActivityDot state={state} /> : null;
}

function JobsEntry() {
  const { data: jobs = [] } = useJobs();
  const showJobs = useUi((s) => s.showJobs);
  const openJobs = useUi((s) => s.openJobs);
  const needs = needsUserCount(jobs);
  const running = runningJobCount(jobs);
  return (
    <button
      onClick={() => openJobs()}
      className={clsx(
        "mb-2 flex h-7 w-full items-center gap-2 rounded-md px-2 text-left",
        showJobs ? "bg-selected" : "text-muted hover:bg-hover hover:text-fg",
      )}
    >
      <Clock size={14} />
      <span className="flex-1">Jobs</span>
      {running > 0 && <ActivityDot state="working" title={`${plural(running, "job")} running`} />}
      {needs > 0 && (
        <span className="rounded-full bg-removed/15 px-1.5 fs-sidebar-xs text-removed" title={`${plural(needs, "run")} ${needs === 1 ? "needs" : "need"} you`}>
          {needs}
        </span>
      )}
    </button>
  );
}

function JobsSection({
  project,
  jobs,
  worktrees,
  jobOf,
}: {
  project: Project;
  jobs: JobOverview[];
  worktrees: Worktree[];
  jobOf: Map<string, string>;
}) {
  const key = `${project.id}:jobsOpen`;
  const expanded = useUi((s) => !!s.collapsed[key]);
  const toggle = useUi((s) => s.toggleCollapsed);
  const openJobs = useUi((s) => s.openJobs);
  const openDialog = useUi((s) => s.openDialog);
  if (jobs.length === 0) return null;
  const needs = needsUserCount(jobs);
  const open = expanded || needs > 0;
  return (
    <>
      <SectionHeader
        open={open}
        onToggle={() => toggle(key)}
        action={
          <IconButton
            label="Schedule a job"
            className="opacity-0 group-hover/section:opacity-100 pointer-coarse:opacity-100"
            onClick={() => openDialog({ kind: "job", jobId: null, projectId: project.id })}
          >
            <Plus size={12} />
          </IconButton>
        }
      >
        Jobs ({jobs.length})
        {needs > 0 && <span className="ml-1 rounded-full bg-removed/15 px-1.5 text-removed normal-case">{needs}</span>}
      </SectionHeader>
      {open &&
        jobs.map((job) => {
          return (
            <div key={job.id}>
              <button
                onClick={() => openJobs(job.id)}
                title={job.prompt}
                className="flex h-7 w-full items-center gap-2 rounded-md pr-2 pl-7 text-left hover:bg-hover"
              >
                <span className={clsx("size-1.5 shrink-0 rounded-full", jobDot(job))} />
                <span className={clsx("min-w-0 flex-1 truncate", !job.enabled && "text-muted")}>{job.name}</span>
                <span className="shrink-0 fs-sidebar-xs text-faint">
                  {jobStatusText(job)}
                </span>
              </button>
              {worktrees
                .filter((w) => jobOf.get(w.path) === job.id)
                .map((wt) => (
                  <WorktreeRow key={wt.path} project={project} worktree={wt} indent />
                ))}
            </div>
          );
        })}
    </>
  );
}

/** The main checkout's house, the pull request's state, or a plain branch. */
function WorktreeIcon({ worktree, pr, git }: { worktree: Worktree; pr: PullRequest | null | undefined; git: boolean }) {
  if (!git) {
    return (
      <Hint title="The project folder itself" className="text-faint">
        <Folder size={13} />
      </Hint>
    );
  }
  if (worktree.isMain) {
    return (
      <Hint title="Main checkout: the repository folder itself" className="text-faint">
        <House size={13} />
      </Hint>
    );
  }
  if (!pr) {
    return (
      <Hint title={`Worktree on branch ${worktree.branch ?? "(detached)"}, no pull request yet`} className="text-faint">
        <GitBranch size={13} />
      </Hint>
    );
  }
  return (
    <Hint title={`Pull request #${pr.number} ${prStateLabel(pr)}: ${pr.title}`}>
      <PrStateIcon pr={pr} size={13} />
    </Hint>
  );
}

/** Agents waiting for an answer, across all projects, so none of them sits unnoticed. */
function NeedsYou({ projects, shown }: { projects: Project[]; shown: Project[] }) {
  const { data: sessions = [] } = useSessions();
  const select = useUi((s) => s.select);
  const setActive = useUi((s) => s.setActiveSession);

  const waiting = sessions
    .filter((s) => s.state.kind === "running" && s.activity === "waiting")
    .map((s) => ({ s, project: projectOfWorktree(projects, s.worktreePath) }))
    .filter(({ project }) => !project || shown.includes(project));
  if (waiting.length === 0) return null;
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
    </div>
  );
}

const checksFailed = (pr: PullRequest) => pr.state === "OPEN" && pr.checksFailed > 0;

function prStateLabel(pr: PullRequest) {
  if (pr.state === "MERGED") return "merged";
  if (pr.state === "CLOSED") return "closed";
  return pr.isDraft ? "draft" : "open";
}

/** Offers the newer release once one was found, and installs it on click. */
function UpdateButton() {
  const { available, status, progress, error } = useUpdates();
  if (!available) return null;
  const installing = status === "installing";
  return (
    <button
      onClick={installUpdate}
      disabled={installing}
      title={
        error
          ? `The update failed: ${error}`
          : `worki ${available.version} is available. Installs it and restarts worki; agents in sandboxes and containers keep running.`
      }
      className="ml-auto flex h-7 items-center gap-1.5 rounded-md bg-accent px-2 text-[12px] font-medium text-accent-fg hover:brightness-110 disabled:opacity-80"
    >
      {installing ? <LoaderCircle size={12} className="animate-spin" /> : <ArrowDownToLine size={12} />}
      {installing
        ? progress !== null
          ? `Updating ${Math.round(progress * 100)}%`
          : "Updating…"
        : error
          ? "Retry update"
          : `Update to ${available.version}`}
    </button>
  );
}

function KeepAwakeButton() {
  const [on, setOn] = useKeepAwake();
  return (
    <button
      onClick={() => setOn(!on)}
      aria-pressed={on}
      title={on ? `Keeping the ${platform.host} awake while agents run. Click to allow sleep.` : `Keep the ${platform.host} awake while agents run`}
      className={clsx(
        "flex size-7 items-center justify-center rounded-md hover:bg-hover",
        on ? "text-accent" : "text-faint hover:text-fg",
      )}
    >
      <Coffee size={14} />
    </button>
  );
}
