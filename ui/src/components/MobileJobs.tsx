import clsx from "clsx";
import { ChevronRight, Pencil, Play, Plus, Search, Trash2 } from "lucide-react";
import { type ReactNode, useEffect, useState } from "react";

import { type JobOverview, type JobRun, type Project, runNeedsUser } from "../lib/api";
import { byNextRun, jobProjectName, placeLabel, runsNeedingUser, scheduleLabel, useDismissRun, useOpenRun, whenLabel } from "../lib/jobs";
import { useJobs, useJobTarget, useProjects } from "../lib/queries";
import { useUi } from "../lib/store";
import { JobSwitch, lastRunOf, RunDuration, StatusPill, useJobActions, useRuns } from "./jobParts";
import { BackButton, MobileCard, MobilePage, MobileSection } from "./MobileCards";
import { Button, IconButton, Input, ProjectLabel } from "./ui";

const SEARCH_FROM = 8;

/** The phone's Jobs tab (ADR 0022): the jobs as cards, and one job on a screen of its own. */
export function MobileJobs() {
  const { data: jobs = [], isSuccess } = useJobs();
  const { data: projects = [] } = useProjects();
  const focused = useUi((s) => s.focusedJob);
  const focusJob = useUi((s) => s.focusJob);
  const job = jobs.find((j) => j.id === focused);
  const gone = isSuccess && focused !== null && !job;
  useEffect(() => {
    if (gone) focusJob(null);
  }, [gone, focusJob]);

  if (job) return <JobScreen key={job.id} job={job} project={projects.find((p) => p.id === job.projectId)} />;
  return <JobList jobs={jobs} projects={projects} loaded={isSuccess} />;
}

function JobList({ jobs, projects, loaded }: { jobs: JobOverview[]; projects: Project[]; loaded: boolean }) {
  const openDialog = useUi((s) => s.openDialog);
  const [query, setQuery] = useState("");
  const projectOf = (job: JobOverview) => projects.find((p) => p.id === job.projectId);
  const needsYou = runsNeedingUser(jobs);
  const shown = jobs
    .filter((j) => `${j.name} ${j.prompt} ${projectOf(j)?.name ?? ""}`.toLowerCase().includes(query.toLowerCase()))
    .sort(byNextRun);
  const sections = [
    { title: "Scheduled", jobs: shown.filter((j) => j.enabled) },
    { title: "Paused", jobs: shown.filter((j) => !j.enabled) },
  ];

  return (
    <MobilePage
      title="Jobs"
      actions={
        <IconButton label="New job" onClick={() => openDialog({ kind: "job", jobId: null, projectId: null })}>
          <Plus size={22} />
        </IconButton>
      }
    >
      {jobs.length > SEARCH_FROM && (
        <div className="relative mt-2">
          <Search size={16} className="absolute top-2.5 left-2.5 text-faint" />
          <Input className="pl-9" placeholder="Search jobs" value={query} onChange={(e) => setQuery(e.target.value)} />
        </div>
      )}
      {needsYou.length > 0 && !query && (
        <MobileSection title="Needs you" warn>
          {needsYou.map(({ job, run }) => (
            <NeedsYouCard key={run.id} job={job} run={run} project={projectOf(job)} />
          ))}
        </MobileSection>
      )}
      {sections.map(
        (s) =>
          s.jobs.length > 0 && (
            <MobileSection key={s.title} title={s.title}>
              {s.jobs.map((job) => (
                <JobCard key={job.id} job={job} project={projectOf(job)} />
              ))}
            </MobileSection>
          ),
      )}
      {loaded && shown.length === 0 && (
        <p className="px-4 py-8 text-center text-[13px] leading-relaxed text-faint">
          {jobs.length > 0
            ? "No job matches."
            : "No jobs yet. A job starts an agent with your prompt on a schedule. Add one with +."}
        </p>
      )}
      <p className="mt-auto px-1 pt-4 text-[12px] text-faint">Jobs run only while worki is open.</p>
    </MobilePage>
  );
}

function NeedsYouCard({ job, run, project }: { job: JobOverview; run: JobRun; project: Project | undefined }) {
  const openRun = useOpenRun();
  const dismissRun = useDismissRun();
  const focusJob = useUi((s) => s.focusJob);
  return (
    <MobileCard warn onOpen={() => (run.worktreePath ? void openRun(job, run) : focusJob(job.id))}>
      <div className="flex min-w-0 items-center gap-2">
        <ProjectLabel name={jobProjectName(project)} />
        <span className="shrink-0 text-[12px] text-muted">{whenLabel(run.startedAt)}</span>
      </div>
      <div className="flex min-w-0 items-center gap-2">
        <span className="min-w-0 flex-1 truncate text-[15px] font-semibold">{job.name}</span>
        <StatusPill run={run} />
      </div>
      {run.message && <span className="line-clamp-3 text-[13px] text-muted">{run.message}</span>}
      <div className="flex gap-2 pt-1" onClick={(e) => e.stopPropagation()}>
        <Button className="flex-1" onClick={() => dismissRun(run.id)}>
          Dismiss
        </Button>
        {run.worktreePath && (
          <Button variant="primary" className="flex-1" onClick={() => openRun(job, run)}>
            Open
          </Button>
        )}
      </div>
    </MobileCard>
  );
}

function JobCard({ job, project }: { job: JobOverview; project: Project | undefined }) {
  const focusJob = useUi((s) => s.focusJob);
  const last = lastRunOf(job);
  return (
    <MobileCard onOpen={() => focusJob(job.id)}>
      <div className="flex min-w-0 items-center gap-2">
        <ProjectLabel name={jobProjectName(project)} />
        <JobSwitch job={job} />
      </div>
      <span className={clsx("truncate text-[15px] font-semibold", !job.enabled && "text-muted")}>{job.name}</span>
      <span className="truncate text-[12px] text-muted">
        {scheduleLabel(job.schedule)}
        {job.enabled && job.nextRunAt && ` · next ${whenLabel(job.nextRunAt)}`}
      </span>
      {last && (
        <span className="flex items-center gap-2 text-[12px] text-faint">
          <StatusPill run={last} />
          {whenLabel(last.startedAt)}
        </span>
      )}
    </MobileCard>
  );
}

function JobScreen({ job, project }: { job: JobOverview; project: Project | undefined }) {
  const focusJob = useUi((s) => s.focusJob);
  const openDialog = useUi((s) => s.openDialog);
  const { run, remove } = useJobActions(job);
  const { runs, all, showAll } = useRuns(job);
  const [fullPrompt, setFullPrompt] = useState(false);
  const target = useJobTarget(job);

  return (
    <div className="flex h-full flex-col">
      <header className="flex shrink-0 items-center border-b border-line bg-bar px-2 pt-safe pb-1.5">
        <BackButton label="Jobs" onClick={() => focusJob(null)} />
        <IconButton
          label="Edit job"
          onClick={() => openDialog({ kind: "job", jobId: job.id, projectId: job.projectId })}
        >
          <Pencil size={18} />
        </IconButton>
        <IconButton label="Delete job" onClick={() => void remove()}>
          <Trash2 size={18} />
        </IconButton>
      </header>
      <div className="flex min-h-0 flex-1 flex-col gap-3 overflow-y-auto px-3 py-3">
        <div className="flex flex-col gap-0.5 px-1">
          <ProjectLabel name={jobProjectName(project)} />
          <h1 className="text-[20px] font-bold">{job.name}</h1>
        </div>
        <button
          onClick={() => setFullPrompt((f) => !f)}
          aria-label={fullPrompt ? "Shorten the prompt" : "Show the whole prompt"}
          className="rounded-xl border border-line bg-panel p-3 text-left"
        >
          <span className={clsx("text-[14px] leading-relaxed whitespace-pre-wrap", !fullPrompt && "line-clamp-5")}>
            {target.text}
          </span>
        </button>
        <dl className="flex flex-col divide-y divide-line rounded-xl border border-line bg-panel px-3">
          <Fact label="On">
            <JobSwitch job={job} />
          </Fact>
          <Fact label="Schedule">{scheduleLabel(job.schedule)}</Fact>
          {job.enabled && job.nextRunAt && <Fact label="Next run">{whenLabel(job.nextRunAt)}</Fact>}
          <Fact label="Works in">{placeLabel(job, project)}</Fact>
          <Fact label={job.workflow ? "Workflow" : "Agent"}>{job.workflow ? target.agent : [target.agent, target.detail].join(" · ")}</Fact>
        </dl>
        <Button variant="primary" className="shrink-0" disabled={run.isPending} onClick={() => run.mutate()}>
          <Play size={16} /> Run now
        </Button>
        <MobileSection title="Runs">
          {runs.length === 0 && <p className="px-1.5 text-[13px] text-faint">No runs yet.</p>}
          {runs.length > 0 && (
            <div className="flex flex-col divide-y divide-line rounded-xl border border-line bg-panel">
              {runs.map((r) => (
                <RunItem key={r.id} job={job} run={r} />
              ))}
            </div>
          )}
          {all ? (
            <p className="px-1.5 text-[12px] text-faint">worki keeps the last 200 runs of the past 90 days.</p>
          ) : (
            <Button variant="ghost" onClick={showAll}>
              Earlier runs
            </Button>
          )}
        </MobileSection>
      </div>
    </div>
  );
}

function Fact({ label, children }: { label: string; children: ReactNode }) {
  return (
    <div className="flex min-h-11 items-center justify-between gap-4 py-1.5 text-[14px]">
      <dt className="shrink-0 text-muted">{label}</dt>
      <dd className="flex min-w-0 text-right">{children}</dd>
    </div>
  );
}

function RunItem({ job, run }: { job: JobOverview; run: JobRun }) {
  const openRun = useOpenRun();
  const dismissRun = useDismissRun();
  return (
    <div className="flex items-center pr-2">
      <button
        disabled={!run.worktreePath}
        onClick={() => openRun(job, run)}
        className="flex min-h-14 min-w-0 flex-1 items-center gap-2 py-2 pl-3 text-left"
      >
        <span className="flex min-w-0 flex-1 flex-col gap-1">
          <span className="flex items-center gap-2 text-[14px] whitespace-nowrap">
            {whenLabel(run.startedAt)}
            <StatusPill run={run} />
          </span>
          <RunDuration run={run} className="text-[12px]" />
          {run.message && <span className="line-clamp-2 text-[12px] text-muted">{run.message}</span>}
        </span>
        {run.worktreePath && <ChevronRight size={16} className="shrink-0 text-faint" />}
      </button>
      {runNeedsUser(run) && (
        <Button small variant="ghost" onClick={() => dismissRun(run.id)}>
          Dismiss
        </Button>
      )}
    </div>
  );
}
