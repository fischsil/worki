import { ask as confirm } from "../lib/native";
import { useMutation, useQuery, useQueryClient } from "@tanstack/react-query";
import clsx from "clsx";
import { BellRing, ChevronRight, Clock, MoreHorizontal, Pause, Pencil, Play, Plus, Search, Trash2 } from "lucide-react";
import { useState } from "react";

import { api, errorMessage, type JobOverview, type JobRun, type Project, runNeedsUser } from "../lib/api";
import { placeLabel, scheduleLabel, STATUS_CLASS, STATUS_LABEL, useDismissRun, useOpenRun, whenLabel } from "../lib/jobs";
import { plural } from "../lib/text";
import { elapsed, useNow } from "../lib/time";
import { keys, useAgentSettings, useJobs, useProjects } from "../lib/queries";
import { useNarrow } from "../lib/narrow";
import { useUi } from "../lib/store";
import { toast } from "../lib/toast";
import { Button, IconButton, Input, ProjectLabel, Select, Switch } from "./ui";
import { Menu } from "./Menu";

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
  const narrow = useNarrow();

  const needsYou = jobs.flatMap((job) => job.runs.filter(runNeedsUser).map((run) => ({ job, run })));
  const shown = jobs
    .filter((j) => !project || j.projectId === project)
    .filter((j) => !query || `${j.name} ${j.prompt}`.toLowerCase().includes(query.toLowerCase()))
    .filter(
      (j) =>
        status === "all" ||
        (status === "needsYou" && j.runs.some(runNeedsUser)) ||
        (status === "active" && j.enabled) ||
        (status === "paused" && !j.enabled),
    )
    .sort((a, b) => (a.nextRunAt ?? Infinity) - (b.nextRunAt ?? Infinity));
  const projectCount = new Set(jobs.map((j) => j.projectId)).size;

  return (
    <div className={clsx("flex h-full flex-col", !narrow && "main-view")}>
      <header
        data-tauri-drag-region
        className={clsx(
          "flex shrink-0 items-center gap-3 border-b border-line bg-bar",
          narrow ? "px-3 pt-safe pb-2" : "main-view-header h-13 px-5",
        )}
      >
        <Clock size={15} className="text-muted" />
        <h1 className="text-[14px] font-semibold">Jobs</h1>
        <span className="text-xs text-muted">
          {plural(jobs.length, "job")} · {plural(projectCount, "project")}
        </span>
        <Button className="ml-auto" onClick={() => openDialog({ kind: "job", jobId: null, projectId: project || null })}>
          <Plus size={13} /> New job
        </Button>
      </header>
      <div
        className={clsx("pane flex min-h-0 flex-1 flex-col gap-3 overflow-y-auto text-[13px]", narrow ? "px-3 py-3" : "px-5 py-4")}
      >
        {needsYou.length > 0 && <NeedsYou items={needsYou} />}
        <div className="flex flex-wrap items-center gap-2">
          <div className={clsx("relative", narrow ? "w-full" : "w-56")}>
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
            {!narrow && (
              <div role="row" className={clsx(ROW, "rounded-t-lg bg-panel/60 text-[11px] font-medium text-faint")}>
                <span />
                <span>Job</span>
                <span>Project</span>
                <span>Agent</span>
                <span>Schedule</span>
                <span>Next run</span>
                <span>Last run</span>
                <span>On</span>
                <span />
              </div>
            )}
            {shown.map((job) => (
              <JobRow
                key={job.id}
                job={job}
                project={projects.find((p) => p.id === job.projectId)}
                open={open === job.id}
                onToggle={() => setOpen(open === job.id ? null : job.id)}
                narrow={narrow}
              />
            ))}
            {shown.length === 0 && <p className="py-6 text-center text-xs text-muted">No job matches these filters.</p>}
          </div>
        )}
        <p className="mt-auto pt-2 text-[11px] text-faint">Jobs run only while worki is open.</p>
      </div>
    </div>
  );
}

const ROW =
  "grid grid-cols-[18px_minmax(0,1.6fr)_minmax(0,1.1fr)_minmax(0,1fr)_minmax(0,0.9fr)_minmax(0,0.9fr)_96px_40px_28px] items-center gap-3 px-3 py-2";

function JobRow({
  job,
  project,
  open,
  onToggle,
  narrow,
}: {
  job: JobOverview;
  project: Project | undefined;
  open: boolean;
  onToggle: () => void;
  narrow: boolean;
}) {
  const qc = useQueryClient();
  const openDialog = useUi((s) => s.openDialog);
  const { data: agents } = useAgentSettings();
  const agent = agents?.profiles.find((p) => p.id === job.profileId)?.name ?? job.profileId;
  const last = job.runs.find((r) => r.status !== "skipped") ?? job.runs[0];
  const refresh = () => qc.invalidateQueries({ queryKey: keys.jobs });
  const onError = (e: unknown) => toast(errorMessage(e));
  const toggle = useMutation({ mutationFn: () => api.setJobEnabled(job.id, !job.enabled), onSuccess: refresh, onError });
  const run = useMutation({
    mutationFn: () => api.runJobNow(job.id),
    onSuccess: () => {
      refresh();
      toast(`${job.name} started.`, "info");
    },
    onError,
  });
  const remove = useMutation({ mutationFn: () => api.deleteJob(job.id), onSuccess: refresh, onError });
  async function confirmDelete() {
    const ok = await confirm(
      `Delete "${job.name}"?\n\nIts runs and the agents' conversations from them are deleted for good. Running runs stop. Worktrees the job made stay.`,
      { title: "Delete job", kind: "warning", okLabel: "Delete" },
    );
    if (ok) remove.mutate();
  }

  const name = <span className={clsx("truncate", job.enabled ? "font-medium" : "text-muted")}>{job.name}</span>;
  const projectName = project?.name ?? "Removed project";
  const nextAt = job.enabled && job.nextRunAt ? whenLabel(job.nextRunAt) : null;
  const lastRun = last ? <StatusPill run={last} /> : <span className="text-faint">never</span>;
  const lastDuration = last && <RunDuration run={last} className="text-[11px]" />;
  const controls = (
    <>
      <span onClick={(e) => e.stopPropagation()}>
        <Switch checked={job.enabled} onChange={() => toggle.mutate()} label={job.enabled ? "Pause job" : "Turn job on"} />
      </span>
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
            { label: "Delete job", icon: <Trash2 size={13} />, danger: true, onSelect: () => void confirmDelete() },
          ]}
        />
      </span>
    </>
  );

  const card = (
    <>
      <div className="flex min-w-0 items-center gap-2">
        <ProjectLabel name={projectName} />
        {controls}
      </div>
      <span className="flex min-w-0 text-[15px]">{name}</span>
      <span className="truncate text-[12px] text-muted">
        {scheduleLabel(job.schedule)} · {!job.enabled ? "paused" : nextAt ? `next ${nextAt}` : "no next run"} · {agent}
      </span>
      <span className="flex items-center gap-2">
        {lastRun}
        {lastDuration}
      </span>
    </>
  );

  return (
    <div className={clsx("group/job last:rounded-b-lg", open && "bg-hover/40")}>
      <div
        role="row"
        className={clsx(
          "cursor-pointer",
          narrow ? "flex flex-col gap-1.5 px-3 py-2.5" : [ROW, "hover:bg-hover", !open && "group-last/job:rounded-b-lg"],
        )}
        onClick={onToggle}
      >
        {narrow ? (
          card
        ) : (
          <>
            <ChevronRight size={13} className={clsx("text-faint transition-transform", open && "rotate-90")} />
            {name}
            <span className="flex min-w-0 flex-col">
              <span className="truncate">{projectName}</span>
              <span className="truncate text-[11px] text-muted">{placeLabel(job.place, project)}</span>
            </span>
            <span className="flex min-w-0 flex-col">
              <span className="truncate">{agent}</span>
              <span className="truncate text-[11px] text-muted">
                {[job.model ?? "default", job.effort].filter(Boolean).join(" · ")}
              </span>
            </span>
            <span className="truncate text-muted">{scheduleLabel(job.schedule)}</span>
            <span className="truncate text-muted">{nextAt ?? "—"}</span>
            <span className="flex min-w-0 flex-col items-start gap-0.5">
              {lastRun}
              {lastDuration}
            </span>
            {controls}
          </>
        )}
      </div>
      {open && <Runs job={job} onRun={() => run.mutate()} />}
    </div>
  );
}

function Runs({ job, onRun }: { job: JobOverview; onRun: () => void }) {
  const openDialog = useUi((s) => s.openDialog);
  const [all, setAll] = useState(false);
  const { data: allRuns } = useQuery({ queryKey: keys.jobRuns(job.id), queryFn: () => api.jobRuns(job.id), enabled: all });
  const runs = all && allRuns ? allRuns : job.runs;
  return (
    <div className="mx-3 mb-3 flex flex-col gap-1 rounded-md border border-line bg-panel p-3">
      <p className="mb-1 line-clamp-2 text-xs text-muted">{job.prompt}</p>
      {runs.length === 0 && <p className="text-xs text-faint">No runs yet.</p>}
      {runs.map((run) => (
        <RunRow key={run.id} job={job} run={run} />
      ))}
      {all && allRuns && <p className="text-[11px] text-faint">worki keeps the last 200 runs of the past 90 days.</p>}
      <div className="mt-1 flex gap-2">
        <Button onClick={onRun}>
          <Play size={12} /> Run now
        </Button>
        <Button onClick={() => openDialog({ kind: "job", jobId: job.id, projectId: job.projectId })}>
          <Pencil size={12} /> Edit
        </Button>
        {!all && (
          <Button variant="ghost" onClick={() => setAll(true)}>
            Earlier runs
          </Button>
        )}
      </div>
    </div>
  );
}

function RunRow({ job, run }: { job: JobOverview; run: JobRun }) {
  const openRun = useOpenRun();
  const dismissRun = useDismissRun();
  return (
    <div className="flex flex-wrap items-center gap-x-3 gap-y-1 py-1 text-xs md:grid md:grid-cols-[120px_110px_64px_minmax(0,1fr)_auto] md:py-0.5">
      <span>{whenLabel(run.startedAt)}</span>
      <span>
        <StatusPill run={run} />
      </span>
      <RunDuration run={run} />
      <span className="truncate text-muted" title={run.message ?? undefined}>
        {run.message ?? ""}
      </span>
      <span className="flex gap-1">
        {runNeedsUser(run) && (
          <Button variant="ghost" className="h-6 px-2 text-xs" onClick={() => dismissRun(run.id)}>
            Dismiss
          </Button>
        )}
        {run.worktreePath && (
          <Button variant="ghost" className="h-6 px-2 text-xs text-accent" onClick={() => openRun(job, run)}>
            Open session
          </Button>
        )}
      </span>
    </div>
  );
}

function RunDuration({ run, className }: { run: JobRun; className?: string }) {
  const now = useNow(run.finishedAt === null);
  if (run.status === "skipped") return <span />;
  return (
    <span className={clsx("text-muted tabular-nums", className)} title="Duration">
      {elapsed(run.startedAt * 1000, run.finishedAt === null ? now : run.finishedAt * 1000)}
    </span>
  );
}

function StatusPill({ run }: { run: JobRun }) {
  return (
    <span className={clsx("rounded-full px-2 py-0.5 text-[11px] whitespace-nowrap", STATUS_CLASS[run.status])}>
      {STATUS_LABEL[run.status]}
    </span>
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
        <div key={run.id} className="flex flex-wrap items-center gap-x-3 gap-y-1 rounded-md px-1 py-1 text-xs hover:bg-hover">
          <span className="w-full truncate font-medium md:w-40">{job.name}</span>
          <StatusPill run={run} />
          <span className="min-w-0 flex-1 truncate text-muted">
            {whenLabel(run.startedAt)}
            {run.message ? ` · ${run.message}` : ""}
          </span>
          {run.worktreePath && (
            <Button className="h-6 px-2 text-xs" onClick={() => openRun(job, run)}>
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
        A job starts an agent with your prompt on a schedule, in a fresh worktree, the same worktree, the main checkout or
        a folder project.
      </p>
      <Button variant="primary" onClick={onCreate}>
        New job
      </Button>
    </div>
  );
}
