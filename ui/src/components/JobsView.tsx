import clsx from "clsx";
import { BellRing, Clock, MoreHorizontal, Pause, Pencil, Play, Plus, Search, Trash2 } from "lucide-react";
import { useState } from "react";

import { type JobOverview, type JobRun, runNeedsUser } from "../lib/api";
import { byNextRun, groupJobs, type JobGroup, jobProjectName, placeLabel, runsNeedingUser, scheduleLabel, useOpenRun, whenLabel } from "../lib/jobs";
import { useJobs, useJobTarget, useProjects } from "../lib/queries";
import { useUi } from "../lib/store";
import { plural } from "../lib/text";
import { JobSwitch, lastRunOf, RunDuration, StatusPill, useJobActions } from "./jobParts";
import { JobPanel } from "./JobPanel";
import { Menu } from "./Menu";
import { Button, IconButton, Input, Select } from "./ui";
import { ViewHeader } from "./ViewHeader";

type StatusFilter = "all" | "needsYou" | "active" | "paused";

export function JobsView() {
  const { data: jobs = [], isFetched } = useJobs();
  const { data: projects = [] } = useProjects();
  const openDialog = useUi((s) => s.openDialog);
  const open = useUi((s) => s.focusedJob);
  const setOpen = useUi((s) => s.focusJob);
  const [query, setQuery] = useState("");
  const [project, setProject] = useState("");
  const [status, setStatus] = useState<StatusFilter>("all");

  const needsYou = runsNeedingUser(jobs);
  const groups = groupJobs(jobs);
  const selected = groups.find((g) => g.groupId === open || g.members.some((m) => m.id === open));
  const shown = groups
    .filter((g) => !project || g.members.some((m) => m.projectId === project))
    .filter((j) => !query || `${j.name} ${j.prompt}`.toLowerCase().includes(query.toLowerCase()))
    .filter(
      (j) =>
        status === "all" ||
        (status === "needsYou" && j.runs.some(runNeedsUser)) ||
        (status === "active" && j.enabled) ||
        (status === "paused" && !j.enabled),
    )
    .sort(byNextRun);
  const projectCount = new Set(jobs.map((j) => j.projectId)).size;

  return (
    <div className="main-view flex h-full flex-col">
      <ViewHeader icon={<Clock size={15} className="text-muted" />} title="Jobs" count={<>{plural(jobs.length, "job")} · {plural(projectCount, "project")}</>}>
        <Button className="ml-auto" onClick={() => openDialog({ kind: "job", jobId: null, projectId: project || null })}>
          <Plus size={13} /> New job
        </Button>
      </ViewHeader>
      <div className="main-view-panes flex min-h-0 flex-1">
        <div className="pane flex min-h-0 min-w-[320px] flex-1">
          <div className="flex min-h-0 flex-1 flex-col gap-3 overflow-y-auto px-5 py-4 text-[13px]">
            {needsYou.length > 0 && <NeedsYou items={needsYou} />}
            <div className="flex flex-wrap items-center gap-2">
              <div className="relative w-56">
                <Search size={13} className="absolute top-2 left-2 text-faint" />
                <Input className="pl-7" placeholder="Search jobs" value={query} onChange={(e) => setQuery(e.target.value)} />
              </div>
              <Select className="h-8 text-[13px]" value={project} onChange={(e) => setProject(e.target.value)} aria-label="Project">
                <option value="">All projects</option>
                {projects.map((p) => (
                  <option key={p.id} value={p.id}>
                    {p.name}
                  </option>
                ))}
              </Select>
              <Select
                className="h-8 text-[13px]"
                value={status}
                onChange={(e) => setStatus(e.target.value as StatusFilter)}
                aria-label="Status"
              >
                <option value="all">All statuses</option>
                <option value="needsYou">Needs you</option>
                <option value="active">On</option>
                <option value="paused">Paused</option>
              </Select>
            </div>
            {isFetched && jobs.length === 0 ? (
              <Empty onCreate={() => openDialog({ kind: "job", jobId: null, projectId: null })} />
            ) : (
              <div role="table" className="flex flex-col divide-y divide-line rounded-lg border border-line">
                <div role="row" className={clsx(selected ? NARROW_ROW : ROW, "rounded-t-lg bg-panel/60 text-[11px] font-medium text-faint")}>
                  <span>Job</span>
                  {!selected && (
                    <>
                      <span>Project</span>
                      <span>Agent</span>
                      <span>Schedule</span>
                      <span>Next run</span>
                    </>
                  )}
                  <span>Last run</span>
                  <span>On</span>
                  <span />
                </div>
                {shown.map((group) => (
                  <JobRow
                    key={group.groupId}
                    job={group}
                    projectName={
                      group.members.length === 1
                        ? jobProjectName(projects.find((p) => p.id === group.projectId))
                        : plural(group.members.length, "project")
                    }
                    place={placeLabel(group, projects.find((p) => p.id === group.projectId))}
                    open={selected?.groupId === group.groupId}
                    narrow={!!selected}
                    onToggle={() => setOpen(selected?.groupId === group.groupId ? null : group.groupId)}
                  />
                ))}
                {shown.length === 0 && <p className="py-6 text-center text-xs text-muted">No job matches these filters.</p>}
              </div>
            )}
            <p className="mt-auto pt-2 text-[11px] text-faint">Jobs run only while worki is open.</p>
          </div>
        </div>
        {selected && <JobPanel key={selected.groupId} group={selected} onClose={() => setOpen(null)} />}
      </div>
    </div>
  );
}

const NARROW_ROW = "grid grid-cols-[minmax(0,1fr)_96px_40px_28px] items-center gap-3 px-3 py-2";
const ROW =
  "grid grid-cols-[minmax(0,1.6fr)_minmax(0,1.1fr)_minmax(0,1fr)_minmax(0,0.9fr)_minmax(0,0.9fr)_96px_40px_28px] items-center gap-3 px-3 py-2";

function JobRow({
  job,
  projectName,
  place,
  open,
  narrow,
  onToggle,
}: {
  job: JobGroup;
  narrow: boolean;
  projectName: string;
  place: string;
  open: boolean;
  onToggle: () => void;
}) {
  const openDialog = useUi((s) => s.openDialog);
  const target = useJobTarget(job);
  const last = lastRunOf(job);
  const { toggle, run, remove } = useJobActions(job);

  return (
    <div className={clsx("group/job last:rounded-b-lg", open && "bg-accent/10")}>
      <div role="row" className={clsx(narrow ? NARROW_ROW : ROW, "cursor-pointer hover:bg-hover group-last/job:rounded-b-lg")} onClick={onToggle}>
        <span className={clsx("truncate", job.enabled ? "font-medium" : "text-muted")}>{job.name}</span>
        {!narrow && (
          <>
            <span className="flex min-w-0 flex-col">
              <span className="truncate">{projectName}</span>
              <span className="truncate text-[11px] text-muted">{place}</span>
            </span>
            <span className="flex min-w-0 flex-col">
              <span className="truncate">{target.name}</span>
              <span className="truncate text-[11px] text-muted">{target.detail}</span>
            </span>
            <span className="truncate text-muted">{scheduleLabel(job.schedule)}</span>
            <span className="truncate text-muted">{job.enabled && job.nextRunAt ? whenLabel(job.nextRunAt) : "—"}</span>
          </>
        )}
        <span className="flex min-w-0 flex-col items-start gap-0.5">
          {last ? <StatusPill run={last} /> : <span className="text-faint">never</span>}
          {last && <RunDuration run={last} className="text-[11px]" />}
        </span>
        <JobSwitch job={job} />
        <span onClick={(e) => e.stopPropagation()}>
          <Menu
            trigger={(t) => (
              <IconButton label="Job actions" onClick={t}>
                <MoreHorizontal size={14} />
              </IconButton>
            )}
            items={[
              { label: "Run now", icon: <Play size={13} />, onSelect: () => run.mutate() },
              {
                label: "Edit job…",
                icon: <Pencil size={13} />,
                onSelect: () => openDialog({ kind: "job", jobId: job.id, projectId: job.projectId }),
              },
              {
                label: job.enabled ? "Pause" : "Turn on",
                icon: job.enabled ? <Pause size={13} /> : <Play size={13} />,
                onSelect: () => toggle.mutate(),
              },
              { label: "Delete job", icon: <Trash2 size={13} />, danger: true, onSelect: () => void remove() },
            ]}
          />
        </span>
      </div>
    </div>
  );
}

function NeedsYou({ items }: { items: { job: JobOverview; run: JobRun }[] }) {
  const openRun = useOpenRun();
  return (
    <div className="rounded-lg bg-warn/8 p-2">
      <div className="flex items-center gap-1.5 px-1 pb-1 text-[11px] font-semibold tracking-wide text-warn uppercase">
        <BellRing size={11} /> Needs you
      </div>
      {items.map(({ job, run }) => (
        <div key={run.id} className="flex items-center gap-3 rounded-md px-1 py-1 text-xs hover:bg-hover">
          <span className="w-40 truncate font-medium">{job.name}</span>
          <StatusPill run={run} />
          <span className="min-w-0 flex-1 truncate text-muted">
            {whenLabel(run.startedAt)}
            {run.message ? ` · ${run.message}` : ""}
          </span>
          {run.worktreePath && (
            <Button small onClick={() => openRun(job, run)}>
              Open
            </Button>
          )}
        </div>
      ))}
    </div>
  );
}

function Empty({ onCreate }: { onCreate: () => void }) {
  return (
    <div className="flex flex-col items-center gap-3 py-16 text-center">
      <Clock size={28} className="text-muted" />
      <p className="text-[13px] font-medium">Schedule your first job</p>
      <p className="max-w-sm text-xs leading-relaxed text-muted">
        A job starts an agent with your prompt on a schedule, in the same worktree, a fresh worktree, the main checkout or
        a folder project. Its runs can continue one conversation.
      </p>
      <Button variant="primary" onClick={onCreate}>
        New job
      </Button>
    </div>
  );
}
