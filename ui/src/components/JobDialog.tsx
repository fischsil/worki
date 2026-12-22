import { useMutation, useQuery, useQueryClient } from "@tanstack/react-query";
import clsx from "clsx";
import { ChevronRight, Clock } from "lucide-react";
import { type ChangeEvent, type ComponentProps, type ReactNode, useState } from "react";

import {
  api,
  canChat,
  errorMessage,
  isGit,
  type JobPlace,
  type JobSchedule,
  type JobSpec,
  type Project,
  type ProjectIsolation,
} from "../lib/api";
import { DAY_NAMES, dayPreset, EVERY_DAY, intervalName, WEEKDAYS, whenLabel } from "../lib/jobs";
import {
  keys,
  useAgentSettings,
  useBranches,
  useJobs,
  useProjects,
  useWorkflows,
} from "../lib/queries";
import { useNarrow } from "../lib/narrow";
import { useUi } from "../lib/store";
import { toast } from "../lib/toast";
import { BranchPicker } from "./BranchPicker";
import { ChipInput, chip } from "./ChipInput";
import { IsolationField } from "./IsolationPicker";
import { WorkspaceIsolation } from "./WorkspaceIsolation";
import { WorktreeEnvironmentDialog } from "./WorktreeIsolation";
import { Button, Checkbox, ErrorText, Field, fieldClass, Input, Select, Textarea, WarnText } from "./ui";
import { Dialog } from "./Dialog";
import { ProjectsPick } from "./ProjectsPick";
import { createWorkflowFor, NEW_WORKFLOW, type Target, TargetChoice, WorkflowPick } from "./JobTarget";

type When = "interval" | "daily" | "weekdays" | "weekly";
const INTERVALS = [1, 2, 5, 10, 15, 30, 60, 120, 180, 240, 360, 480, 720];

function whenOf(s: JobSchedule): { when: When; minutes: number; day: number; at: string } {
  if (s.kind === "interval") return { when: "interval", minutes: s.minutes, day: 0, at: "09:00" };
  return { when: dayPreset(s.days), minutes: 60, day: Math.min(...s.days), at: s.at };
}

function scheduleOf(when: When, minutes: number, day: number, at: string): JobSchedule {
  if (when === "interval") return { kind: "interval", minutes };
  return { kind: "days", days: when === "daily" ? EVERY_DAY : when === "weekdays" ? WEEKDAYS : [day], at };
}

function Pick(props: ComponentProps<"select">) {
  return useNarrow() ? <Select {...props} className="h-8 w-full" /> : <select {...props} className={chip} />;
}

export function JobDialog({
  jobId,
  projectId,
  onClose,
  inline,
  after,
}: {
  jobId: string | null;
  projectId: string | null;
  onClose: () => void;
  /** Shows the form as the Jobs screen's detail box, with its buttons put in the screen's header. */
  inline?: (actions: ReactNode) => ReactNode;
  /** Shown under the form in the panel. */
  after?: ReactNode;
}) {
  const qc = useQueryClient();
  const narrow = useNarrow();
  const { data: projects = [] } = useProjects();
  const { data: jobs = [] } = useJobs();
  const { data: agents } = useAgentSettings();
  const agentOptions = useUi((s) => s.agentOptions);
  const editWorkflow = useUi((s) => s.editWorkflow);
  const { data: workflows = [] } = useWorkflows();
  const existing = jobs.find((j) => j.id === jobId);
  const members = existing ? jobs.filter((j) => j.groupId === existing.groupId) : [];
  const start: JobSpec = existing ?? {
    name: "",
    prompt: "",
    profileId: agents?.defaultProfile ?? "claude",
    model: null,
    effort: null,
    permissionMode: null,
    schedule: { kind: "days", days: WEEKDAYS, at: "09:00" },
    place: { kind: "same" },
    isolation: { kind: "inherit" },
    catchUp: true,
    reuseSession: false,
  };
  const startWhen = whenOf(start.schedule);
  const [when, setWhen] = useState(startWhen.when);
  const [minutes, setMinutes] = useState(startWhen.minutes);
  const [day, setDay] = useState(startWhen.day);
  const [at, setAt] = useState(startWhen.at);
  const [profileId, setProfileId] = useState(start.profileId);
  const [model, setModel] = useState(start.model ?? "");
  const [effort, setEffort] = useState(start.effort ?? "");
  const [permissionMode, setPermissionMode] = useState(start.permissionMode ?? "");
  const [projectIds, setProjectIds] = useState<string[]>(() => {
    if (members.length > 0) return members.map((m) => m.projectId);
    const first = projectId ?? projects[0]?.id;
    return first ? [first] : [];
  });
  const project = projectIds[0] ?? "";
  const [place, setPlace] = useState<JobPlace["kind"]>(start.place.kind);
  const [base, setBase] = useState(start.place.kind === "fresh" ? (start.place.base ?? "") : "");
  const [name, setName] = useState(start.name);
  const [prompt, setPrompt] = useState(start.prompt);
  const [target, setTarget] = useState<Target>(start.workflow ? "workflow" : "prompt");
  const [workflow, setWorkflow] = useState(start.workflow ?? workflows[0]?.id ?? NEW_WORKFLOW);
  const runsWorkflow = target === "workflow";
  const [catchUp, setCatchUp] = useState(start.catchUp);
  const [reuseSession, setReuseSession] = useState(start.reuseSession);
  const [isolation, setIsolation] = useState<ProjectIsolation>(start.isolation);
  const [changingIsolation, setChangingIsolation] = useState<string | null>(null);
  const [more, setMore] = useState(false);
  const [error, setError] = useState<string | null>(null);

  const chosen = projects.find((p) => p.id === project);
  const git = !!chosen && isGit(chosen);
  const keptPath = (git && place === "same" && existing?.worktreePath) || undefined;
  const canReuse = !git || place !== "fresh";
  const reusing = canReuse && reuseSession && !runsWorkflow;
  const ownIsolation = git && !chosen.remote && place !== "main" && !keptPath;
  const profiles = agents?.profiles ?? [];
  const options = agentOptions[profileId];
  const models = options?.models.filter((m) => m.value !== "default") ?? [];
  const effortLevels = models.find((m) => m.value === model)?.effortLevels ?? [
    ...new Set(models.flatMap((m) => m.effortLevels)),
  ];
  const schedule = scheduleOf(when, minutes, day, at);
  const { data: next } = useQuery({
    queryKey: ["nextJobRun", schedule],
    queryFn: () => api.nextJobRun(schedule),
    placeholderData: (previous) => previous,
  });

  const workflowName = workflows.find((w) => w.id === workflow)?.name ?? "";
  const runs = (workflowId: string | null) =>
    workflowId
      ? { workflow: workflowId, prompt: "", profileId: "", model: null, effort: null, permissionMode: null }
      : {
          workflow: null,
          prompt,
          profileId,
          model: model.trim() || null,
          effort: effort.trim() || null,
          permissionMode: permissionMode.trim() || null,
        };
  const spec = (workflowId: string | null): JobSpec => ({
    name: name.trim() || (runsWorkflow ? workflowName : prompt.trim().split("\n")[0].slice(0, 60)),
    ...runs(workflowId),
    schedule,
    place: place === "fresh" ? { kind: "fresh", base: base.trim() || null } : { kind: place },
    isolation: ownIsolation ? isolation : { kind: "inherit" },
    catchUp,
    reuseSession: reusing,
  });

  const save = useMutation({
    mutationFn: async (runNow: boolean) => {
      const created = runsWorkflow && workflow === NEW_WORKFLOW ? await createWorkflowFor(name) : null;
      const workflowId = runsWorkflow ? (created?.id ?? workflow) : null;
      const saved = await api.saveJob(existing?.groupId ?? null, projectIds, spec(workflowId), existing?.enabled ?? true);
      if (runNow) await Promise.all(saved.map((job) => api.runJobNow(job.id)));
      return created;
    },
    onSuccess: (created, runNow) => {
      qc.invalidateQueries({ queryKey: keys.jobs });
      if (runNow) toast("The job started. It shows under Jobs.", "info");
      onClose();
      if (created) {
        qc.invalidateQueries({ queryKey: keys.workflows });
        editWorkflow(created.id);
      }
    },
    onError: (e) => setError(errorMessage(e)),
  });

  if (changingIsolation && chosen) {
    return (
      <WorktreeEnvironmentDialog project={chosen} path={changingIsolation} onClose={() => setChangingIsolation(null)} />
    );
  }

  const whenPicker = (
    <Pick value={when} onChange={(e) => setWhen(e.target.value as When)} aria-label="How often">
      <option value="interval">Every</option>
      <option value="daily">Every day</option>
      <option value="weekdays">Every weekday</option>
      <option value="weekly">Every week on</option>
    </Pick>
  );
  const minutesPicker = (
    <Pick value={minutes} onChange={(e) => setMinutes(Number(e.target.value))} aria-label="Interval">
      {[...new Set([...INTERVALS, minutes])]
        .sort((a, b) => a - b)
        .map((m) => (
          <option key={m} value={m}>
            {intervalName(m)}
          </option>
        ))}
    </Pick>
  );
  const dayPicker = (
    <Pick value={day} onChange={(e) => setDay(Number(e.target.value))} aria-label="Day">
      {DAY_NAMES.map((d, i) => (
        <option key={d} value={i}>
          {d}
        </option>
      ))}
    </Pick>
  );
  const TimeInput = narrow ? Input : "input";
  const timePicker = (
    <TimeInput
      type="time"
      className={narrow ? undefined : clsx(chip, "w-28")}
      value={at}
      onChange={(e: ChangeEvent<HTMLInputElement>) => setAt(e.target.value)}
      aria-label="Time"
    />
  );
  const agentPicker = (
    <Pick value={profileId} onChange={(e) => setProfileId(e.target.value)} aria-label="Agent">
      {profiles.map((p) => (
        <option key={p.id} value={p.id} disabled={!canChat(p)}>
          {p.name}
          {canChat(p) ? "" : " (can't chat)"}
        </option>
      ))}
    </Pick>
  );
  const modelPicker = <ChipInput value={model} onChange={setModel} placeholder="default model" label="Model" options={models} />;
  const effortPicker = <ChipInput value={effort} onChange={setEffort} placeholder="default effort" label="Effort" options={effortLevels.map((value) => ({ value }))} />;
  const projectPicker = <ProjectsPick projects={projects} value={projectIds} onChange={setProjectIds} inline={narrow} />;
  const placePicker = (
    <Pick value={place} onChange={(e) => setPlace(e.target.value as JobPlace["kind"])} aria-label="Where">
      <option value="fresh">a fresh worktree</option>
      <option value="same">the same worktree</option>
      <option value="main">the main checkout</option>
    </Pick>
  );
  const promptField = runsWorkflow ? (
    <WorkflowPick value={workflow} onChange={setWorkflow} />
  ) : (
    <Textarea
      className="font-sans text-[13px] pointer-coarse:text-[16px]"
      rows={narrow ? 5 : 3}
      maxRows={10}
      value={prompt}
      onChange={(e) => setPrompt(e.target.value)}
      placeholder="Update outdated dependencies, run the checks and open a PR if they pass."
    />
  );

  return (
    <JobFrame
      inline={inline}
      after={after}
      title={existing ? "Edit job" : "Schedule a job"}
      onClose={onClose}
      footer={
        <>
          {!narrow && <Button onClick={onClose}>Cancel</Button>}
          <Button className="max-md:flex-1" disabled={save.isPending || !project} onClick={() => save.mutate(true)}>
            {existing ? "Save and run now" : "Run once now"}
          </Button>
          <Button variant="primary" className="max-md:flex-1" disabled={save.isPending || !project} onClick={() => save.mutate(false)}>
            {existing ? "Save" : "Schedule"}
          </Button>
        </>
      }
    >
      {narrow ? (
        <>
          <Field label="What to do">
            <TargetChoice value={target} onChange={setTarget} />
            {promptField}
          </Field>
          <Field label="Projects">{projectPicker}</Field>
          {git && <Field label="Works in">{placePicker}</Field>}
          <div className="grid grid-cols-2 gap-3">
            <Field label="Runs">{whenPicker}</Field>
            {when === "interval" && <Field label="Interval">{minutesPicker}</Field>}
            {when === "weekly" && <Field label="Day">{dayPicker}</Field>}
            {when !== "interval" && <Field label="At">{timePicker}</Field>}
          </div>
          {!runsWorkflow && (
            <>
              <Field label="Agent">{agentPicker}</Field>
              <div className="grid grid-cols-2 gap-3">
                <Field label="Model">{modelPicker}</Field>
                <Field label="Effort">{effortPicker}</Field>
              </div>
            </>
          )}
        </>
      ) : (
        <>
          <TargetChoice value={target} onChange={setTarget} />
          <div className="text-[15px] leading-[2.2]">
            {whenPicker}{" "}
            {when === "interval" && minutesPicker}
            {when === "weekly" && dayPicker}
            {when !== "interval" && (
              <>
                {" at "}
                {timePicker}
              </>
            )}
            {runsWorkflow ? (
              " in "
            ) : (
              <>
                {", "}
                {agentPicker} {modelPicker} {effortPicker}
                {" works in "}
              </>
            )}
            {projectPicker}
            {git && (
              <>
                {", in "}
                {placePicker}
              </>
            )}
            {runsWorkflow ? ", runs:" : ", on:"}
          </div>
          {promptField}
        </>
      )}
      {git && place === "main" && (
        <WarnText>
          The agent works in your main checkout, next to your own changes. User Isolation can't run there; use a
          container or no isolation.
        </WarnText>
      )}
      <p className="flex items-center gap-1.5 text-xs text-muted">
        <Clock size={12} />
        {next ? `Next run: ${whenLabel(next)}` : "Pick a time"} · Runs only while worki is open
      </p>
      <button className="flex items-center gap-1 self-start text-xs text-muted hover:text-fg pointer-coarse:min-h-11 pointer-coarse:text-[14px]" onClick={() => setMore((m) => !m)}>
        <ChevronRight size={12} className={clsx("transition-transform", more && "rotate-90")} />
        More options
        {!more && <span className="text-faint">· {catchUp ? "catches up once" : "skips missed runs"}
            {reusing && " · continues its session"}</span>}
      </button>
      {more && (
        <div className="flex flex-col gap-3 rounded-lg border border-line p-3">
          <Field label="Name" note={`Shown in the list of jobs. Empty uses ${runsWorkflow ? "the workflow's name" : "the prompt's first line"}.`}>
            <Input value={name} onChange={(e) => setName(e.target.value)} />
          </Field>
          {git && chosen && place === "fresh" && <BaseField project={chosen} base={base} onChange={setBase} />}
          {!runsWorkflow && (
            <Field label="Permission mode" note="Empty asks before risky tools; the run then waits for you.">
              <ChipInput
                value={permissionMode}
                onChange={setPermissionMode}
                placeholder="default"
                label="Permission mode"
                options={(options?.permissionModes ?? []).map((value) => ({ value }))}
                className={clsx(fieldClass, "h-8 w-full")}
              />
            </Field>
          )}
          {ownIsolation && chosen && <IsolationField project={chosen} value={isolation} onChange={setIsolation} />}
          {!ownIsolation && chosen && !chosen.remote && (
            <WorkspaceIsolation project={chosen} path={keptPath} onChange={setChangingIsolation} />
          )}
          <Checkbox checked={catchUp} onChange={setCatchUp}>
            Run once at start when worki was closed at run time
          </Checkbox>
          {!runsWorkflow && (
            <Checkbox
              checked={reusing}
              onChange={setReuseSession}
              disabled={!canReuse}
              hint={!canReuse && "A fresh worktree has no last session. Pick the same worktree or the main checkout."}
            >
              Continue the last run's session instead of starting a new one
            </Checkbox>
          )}
        </div>
      )}
      {error && <ErrorText>{error}</ErrorText>}
    </JobFrame>
  );
}

function JobFrame({
  inline,
  after,
  title,
  onClose,
  footer,
  children,
}: {
  inline?: (actions: ReactNode) => ReactNode;
  after?: ReactNode;
  title: string;
  onClose: () => void;
  footer: ReactNode;
  children: ReactNode;
}) {
  if (!inline)
    return (
      <Dialog fullOnPhone title={title} onClose={onClose} width={540} footer={footer}>
        {children}
      </Dialog>
    );
  return (
    <div className="pane flex min-w-0 flex-1 flex-col text-[13px]">
      <header className="flex h-11 shrink-0 items-center border-b border-line px-4">
        <h2 className="font-semibold">{title}</h2>
      </header>
      <div className="flex min-h-0 flex-1 flex-col gap-4 overflow-y-auto p-4">
        {children}
        {after}
      </div>
      {inline(footer)}
    </div>
  );
}

/** Empty follows the project's base branch, also when it changes later. */
function BaseField({ project, base, onChange }: { project: Project; base: string; onChange: (b: string) => void }) {
  const { data: branches = [] } = useBranches(project.id);
  const value = base || project.defaultBase;
  return (
    <Field label="Branch from" note={!base && "The project's base branch."}>
      <BranchPicker
        value={value}
        branches={branches.length > 0 ? branches : [value]}
        onChange={(b) => onChange(b === project.defaultBase ? "" : b)}
      />
    </Field>
  );
}
