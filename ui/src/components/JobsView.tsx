import clsx from "clsx";
import { Clock, MoreHorizontal, Pause, Pencil, Play, Search, Trash2 } from "lucide-react";
import { useState } from "react";

import { type JobOverview, type JobRun, runNeedsUser } from "../lib/api";
import { byNextRun, groupJobs, type JobGroup, jobProjectName, placeLabel, runsNeedingUser, scheduleLabel, useOpenRun, whenLabel } from "../lib/jobs";
import { useJobs, useJobTarget, useProjects } from "../lib/queries";
import { useUi } from "../lib/store";
import { plural } from "../lib/text";
import { JobSwitch, lastRunOf, NeedsYouBox, NeedsYouRow, RunDuration, StatusPill, useJobActions } from "./jobParts";
import { JobRuns } from "./JobPanel";
import { ResizablePane } from "./ResizeHandle";
import { Menu } from "./Menu";
import { Button, IconButton, Input, Select } from "./ui";
import { JobDialog } from "./JobDialog";
import { ListBar, useHeaderActions, ViewHeader } from "./ViewHeader";

type StatusFilter = "all" | "needsYou" | "active" | "paused";

export function JobsView() {
  const { data: jobs = [], isFetched } = useJobs();
  const { data: projects = [] } = useProjects();
  const open = useUi((s) => s.focusedJob);
  const setOpen = useUi((s) => s.focusJob);
  const [query, setQuery] = useState("");
  const [project, setProject] = useState("");
  const [status, setStatus] = useState<StatusFilter>("all");
  const [creating, setCreating] = useState(false);
  const [resets, setResets] = useState(0);
  const header = useHeaderActions();
  const select = (groupId: string | null) => {
    setCreating(false);
    setOpen(groupId);
  };
  const create = () => {
    setCreating(true);
    setOpen(null);
  };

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
        {header.slot}
      </ViewHeader>
      <div className="main-view-panes flex min-h-0 flex-1">
        <ResizablePane panel="jobList" edge="right" className="flex-col text-[13px]">
          <ListBar noun="job" onNew={create}>
            <div className="relative ml-1 min-w-0 flex-1">
              <Search size={13} className="absolute top-2 left-2 text-faint" />
              <Input className="h-7 pl-7" placeholder="Search jobs" value={query} onChange={(e) => setQuery(e.target.value)} />
            </div>
          </ListBar>
          <div className="flex min-h-0 flex-1 flex-col gap-3 overflow-y-auto p-3">
          {needsYou.length > 0 && <NeedsYou items={needsYou} />}
          <div className="flex flex-wrap items-center gap-2">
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
            <Empty onCreate={create} />
          ) : (
            <div role="table" className="flex flex-col divide-y divide-line rounded-lg border border-line">
              <div role="row" className={clsx(ROW, "rounded-t-lg bg-panel/60 text-[11px] font-medium text-faint")}>
                <span>Job</span>
                <span>Last run</span>
                <span>On</span>
                <span />
              </div>
              {creating && (
                <div role="row" className={clsx(ROW, "bg-selected font-semibold")}>
                  <span>New job</span>
                </div>
              )}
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
                  onToggle={() => select(selected?.groupId === group.groupId ? null : group.groupId)}
                  onEdit={() => select(group.groupId)}
                />
              ))}
              {shown.length === 0 && <p className="py-6 text-center text-xs text-muted">No job matches these filters.</p>}
            </div>
          )}
          <p className="mt-auto pt-2 text-[11px] text-faint">Jobs run only while worki is open.</p>
          </div>
        </ResizablePane>
        {creating ? (
          <JobDialog jobId={null} projectId={project || null} onClose={() => setCreating(false)} inline={header.portal} />
        ) : selected ? (
          <JobDialog
            key={`${selected.groupId}:${resets}`}
            jobId={selected.id}
            projectId={selected.projectId}
            onClose={() => setResets((n) => n + 1)}
            inline={header.portal}
            after={<JobRuns group={selected} />}
          />
        ) : (
          <div className="pane flex min-w-0 flex-1 items-center justify-center p-6 text-center text-[13px] text-muted">
            Select a job to change it, or + to add one.
          </div>
        )}
      </div>
    </div>
  );
}

const ROW = "grid grid-cols-[minmax(0,1fr)_96px_40px_28px] items-center gap-3 px-3 py-2";

function JobRow({
  job,
  projectName,
  place,
  open,
  onToggle,
  onEdit,
}: {
  job: JobGroup;
  onEdit: () => void;
  projectName: string;
  place: string;
  open: boolean;
  onToggle: () => void;
}) {
  const target = useJobTarget(job);
  const last = lastRunOf(job);
  const { toggle, run, remove } = useJobActions(job);

  return (
    <div className={clsx("group/job last:rounded-b-lg", open && "bg-selected")}>
      <div role="row" className={clsx(ROW, "cursor-pointer hover:bg-hover group-last/job:rounded-b-lg")} onClick={onToggle}>
        <span className="flex min-w-0 flex-col">
          <span className={clsx("truncate", job.enabled ? "font-medium" : "text-muted")}>{job.name}</span>
          <span className="truncate text-[11px] text-muted" title={`${target.name} · ${place}`}>
            {[scheduleLabel(job.schedule), projectName, job.enabled && job.nextRunAt && `next ${whenLabel(job.nextRunAt)}`].filter(Boolean).join(" · ")}
          </span>
        </span>
        <span className="flex min-w-0 flex-col items-start gap-0.5">
          {last ? <StatusPill run={last} /> : <span className="text-faint">never</span>}
          {last && <RunDuration run={last} className="text-[11px]" />}
        </span>
        <JobSwitch job={job} />
        <span onClick={(e) => e.stopPropagation()}>
          <Menu
            trigger={(t) => (
              <IconButton label="Job actions" onClick={t} className="opacity-0 group-hover/job:opacity-100 focus-visible:opacity-100">
                <MoreHorizontal size={14} />
              </IconButton>
            )}
            items={[
              { label: "Run now", icon: <Play size={13} />, onSelect: () => run.mutate() },
              {
                label: "Edit job…",
                icon: <Pencil size={13} />,
                onSelect: onEdit,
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
    <NeedsYouBox>
      {items.map(({ job, run }) => (
        <NeedsYouRow key={run.id} name={job.name} run={run}>
          {run.worktreePath && (
            <Button small onClick={() => openRun(job, run)}>
              Open
            </Button>
          )}
        </NeedsYouRow>
      ))}
    </NeedsYouBox>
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
