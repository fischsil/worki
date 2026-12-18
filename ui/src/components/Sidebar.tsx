import clsx from "clsx";
import {
  ChevronRight,
  Folder,
  FolderGit2,
  ListFilter,
  MoreHorizontal,
  Plus,
  RefreshCw,
  Server,
  Settings,
} from "lucide-react";
import { useMemo } from "react";

import { isGit, type Project } from "../lib/api";
import { isJobWorktree } from "../lib/jobs";
import {
  useAddProject,
  useFetchingProject,
  useFetchProject,
  useJobs,
  useOpenPullRequests,
  useProjects,
  useWorktrees,
} from "../lib/queries";
import { useUi } from "../lib/store";
import { ActivityButton } from "./ActivityPanel";
import { ResizeHandle } from "./ResizeHandle";
import { ErrorText, Hint, IconButton } from "./ui";
import { Menu } from "./Menu";
import { kbd, platform } from "../lib/platform";
import { FolderActivity, JobsEntry, JobsSection } from "./SidebarJobs";
import { KeepAwakeButton, UpdateButton } from "./StatusButtons";
import { NeedsYou, projectActions, PullRequestSection, WorktreeRow } from "./SidebarRows";
import { ProjectCard, useAccountFilter, useProjectAccounts, useProjectReorder } from "./sidebarProjects";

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
