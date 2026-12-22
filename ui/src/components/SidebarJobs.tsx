import clsx from "clsx";
import type { ReactNode } from "react";
import { Clock, Plus, UserRound, Workflow } from "lucide-react";

import { type JobOverview, type Project, type Worktree } from "../lib/api";
import { jobDot, jobStatusText, needsUserCount, runningJobCount } from "../lib/jobs";
import { useExperts, useJobs, useSessions, useWorkflows } from "../lib/queries";
import { type Page, useUi } from "../lib/store";
import { plural } from "../lib/text";
import { ActivityDot, summarize } from "./ActivityDot";
import { IconButton } from "./ui";
import { SectionHeader, WorktreeRow } from "./SidebarRows";

export function FolderActivity({ path }: { path: string }) {
  const { data: sessions = [] } = useSessions();
  const state = summarize(sessions.filter((s) => s.worktreePath === path));
  return state ? <ActivityDot state={state} /> : null;
}

export function JobsEntry() {
  const { data: jobs = [] } = useJobs();
  const showJobs = useUi((s) => s.showJobs);
  const openJobs = useUi((s) => s.openJobs);
  const needs = needsUserCount(jobs);
  const running = runningJobCount(jobs);
  return (
    <button
      onClick={() => openJobs()}
      className={clsx(
        "mb-0.5 flex h-7 w-full items-center gap-2 rounded-md px-2 text-left",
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

export function LibraryEntries() {
  const { data: workflows = [] } = useWorkflows();
  const { data: experts = [] } = useExperts();
  return (
    <div className="mb-2">
      <PageEntry page="workflows" icon={<Workflow size={14} />} label="Workflows" count={workflows.length} />
      <PageEntry page="experts" icon={<UserRound size={14} />} label="Experts" count={experts.length} />
    </div>
  );
}

function PageEntry({ page, icon, label, count }: { page: Page; icon: ReactNode; label: string; count: number }) {
  const on = useUi((s) => s.page === page || (page === "workflows" && s.page === "editor"));
  const openPage = useUi((s) => s.openPage);
  return (
    <button
      onClick={() => openPage(page)}
      className={clsx(
        "mb-0.5 flex h-7 w-full items-center gap-2 rounded-md px-2 text-left",
        on ? "bg-selected" : "text-muted hover:bg-hover hover:text-fg",
      )}
    >
      {icon}
      <span className="flex-1">{label}</span>
      {count > 0 && <span className="fs-sidebar-xs text-faint">{count}</span>}
    </button>
  );
}

export function JobsSection({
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
