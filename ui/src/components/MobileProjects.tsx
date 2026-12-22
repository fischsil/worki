import clsx from "clsx";
import { ChevronRight, MoreHorizontal, Plus, RefreshCw, Server, Settings2 } from "lucide-react";

import { isGit, type Project, type Worktree, worktreeLabel } from "../lib/api";
import { lastStep } from "../lib/activities";
import {
  useAddProject,
  useFetchingProject,
  useFetchProject,
  useProjects,
  useSessions,
  useWorktrees,
} from "../lib/queries";
import { useUi } from "../lib/store";
import { plural } from "../lib/text";
import { ActivityDot, stateLabel, summarize } from "./ActivityDot";
import { Menu } from "./Menu";
import { MobilePage } from "./MobileCards";
import {
  checksFailed,
  projectActions,
  prStateLabel,
  PullRequestSections,
  useShownPullRequests,
  useWorktreeSummary,
  WorktreeIcon,
} from "./SidebarRows";
import { AccountFilterMenu, AddProjectMenu, useAccountFilter } from "./sidebarProjects";
import { ErrorText, IconButton } from "./ui";
import { RemoveWorktreeButton } from "./worktreeActions";

/** The phone's Projects tab (ADR 0022): every worktree, a card per project. What waits and the jobs
 * have their own tabs. */
export function MobileProjects() {
  const { data: allProjects = [], isSuccess } = useProjects();
  const filter = useAccountFilter(allProjects);
  const addProject = useAddProject();

  return (
    <MobilePage
      title="Projects"
      className="gap-3"
      actions={
        <>
          <AccountFilterMenu filter={filter} size={20} />
          <AddProjectMenu addProject={addProject} size={22} />
        </>
      }
    >
      {addProject.error && <ErrorText>{String(addProject.error)}</ErrorText>}
      {filter.visible.map((p) => (
        <ProjectCard key={p.id} project={p} />
      ))}
      {isSuccess && filter.visible.length === 0 && (
        <p className="px-1 py-8 text-center text-[13px] text-faint">
          {allProjects.length === 0 ? "No projects yet. Add one with +." : "No projects use this account."}
        </p>
      )}
    </MobilePage>
  );
}

function ProjectCard({ project }: { project: Project }) {
  const git = isGit(project);
  const openKey = `${project.id}:mobileOpen`;
  const open = useUi((s) => !!s.collapsed[openKey]);
  const toggle = useUi((s) => s.toggleCollapsed);
  const openDialog = useUi((s) => s.openDialog);
  const { data: worktrees = [], error } = useWorktrees(project.id);
  const { data: sessions = [] } = useSessions();
  const activity = summarize(sessions.filter((s) => worktrees.some((w) => w.path === s.worktreePath)));
  const fetchProject = useFetchProject();
  const fetching = useFetchingProject(project.id);

  return (
    <section aria-label={project.name} className="rounded-xl border border-line bg-panel">
      <div className="flex min-h-14 items-center pr-1">
        <button
          onClick={() => toggle(openKey)}
          aria-expanded={open}
          className="flex min-h-14 min-w-0 flex-1 items-center gap-2 pl-3 text-left"
        >
          <ChevronRight size={17} className={clsx("shrink-0 text-faint transition-transform", open && "rotate-90")} />
          <span className="truncate text-[17px] font-semibold">{project.name}</span>
          {project.remote && <Server size={14} className="shrink-0 text-faint" />}
          {fetching && <RefreshCw size={14} className="shrink-0 animate-spin text-faint" />}
          {!open && (
            <span className="ml-auto flex shrink-0 items-center gap-2 pr-1 text-[13px] text-faint">
              {git && worktrees.length}
              {activity && <ActivityDot state={activity} />}
            </span>
          )}
        </button>
        <IconButton label={`New in ${project.name}`} onClick={() => openDialog({ kind: "newWorktree", projectId: project.id })}>
          <Plus size={20} />
        </IconButton>
        <Menu
          trigger={(openMenu) => (
            <IconButton label={`Actions for ${project.name}`} onClick={openMenu}>
              <MoreHorizontal size={20} />
            </IconButton>
          )}
          items={[
            ...projectActions(project, openDialog, () => fetchProject.mutate(project), fetching),
            { label: "Project settings…", icon: <Settings2 size={13} />, onSelect: () => openDialog({ kind: "projectSettings", projectId: project.id }) },
          ]}
        />
      </div>
      {open && (
        <>
          {error && <p className="border-t border-line px-3 py-2 text-[13px] text-removed">{String(error)}</p>}
          {worktrees.map((w) => (
            <WorktreeItem key={w.path} project={project} worktree={w} />
          ))}
          {git && <PullRequests project={project} worktrees={worktrees} />}
        </>
      )}
    </section>
  );
}

function WorktreeItem({ project, worktree }: { project: Project; worktree: Worktree }) {
  const select = useUi((s) => s.select);
  const git = isGit(project);
  const { pr, dirty, comments, busy, activity } = useWorktreeSummary(project, worktree);
  const name = git ? worktreeLabel(worktree) : "Project folder";
  const facts = [
    worktree.isMain && git && "Main checkout",
    busy ? (lastStep(busy) ?? busy.title) : activity && stateLabel[activity],
    pr && checksFailed(pr) && `${plural(pr.checksFailed, "check")} failed`,
    dirty > 0 && `${plural(dirty, "file")} not committed`,
    comments > 0 && plural(comments, "comment"),
    pr && `#${pr.number} ${prStateLabel(pr)}`,
  ].filter(Boolean);

  return (
    <div className="flex items-center border-t border-line pr-1">
      <button
        onClick={() => select(project.id, worktree.path)}
        className="flex min-h-15 min-w-0 flex-1 items-center gap-3 py-2 pl-3.5 text-left"
      >
        <WorktreeIcon worktree={worktree} pr={pr} git={git} size={17} />
        <span className="flex min-w-0 flex-1 flex-col gap-0.5">
          <span className={clsx("truncate text-[15px]", worktree.prunable && "text-faint line-through")}>{name}</span>
          {facts.length > 0 && (
            <span className={clsx("truncate text-[12px]", activity === "waiting" ? "text-warn" : "text-faint")}>
              {facts.join(" · ")}
            </span>
          )}
        </span>
        {activity && <ActivityDot state={activity} />}
      </button>
      {worktree.isMain ? (
        <span className="w-2 shrink-0" />
      ) : (
        <RemoveWorktreeButton projectId={project.id} path={worktree.path} name={name} />
      )}
    </div>
  );
}

/** Open pull requests without a worktree; the others already have their row. */
function PullRequests({ project, worktrees }: { project: Project; worktrees: Worktree[] }) {
  const prs = useShownPullRequests(project).filter((pr) => !worktrees.some((w) => !w.isMain && w.branch === pr.branch));
  return (
    <div className={clsx(prs.length > 0 && "border-t border-line pb-2")}>
      <PullRequestSections project={project} worktrees={worktrees} prs={prs} />
    </div>
  );
}
