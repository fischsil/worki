import { useMutation, useQuery, useQueryClient } from "@tanstack/react-query";
import clsx from "clsx";
import { Check, ChevronRight, Clock } from "lucide-react";
import { type KeyboardEvent, useRef, useState } from "react";
import { createPortal } from "react-dom";

import {
  api,
  canChat,
  errorMessage,
  isGit,
  isolationLabel,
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
  useProjectDefaultIsolation,
  useProjects,
  useWorktrees,
} from "../lib/queries";
import { useUi } from "../lib/store";
import { toast } from "../lib/toast";
import { BranchPicker } from "./BranchPicker";
import { useEffectiveIsolation, WorktreeEnvironmentDialog } from "./WorktreeIsolation";
import { IsolationPicker } from "./IsolationPicker";
import { Button, Checkbox, ErrorText, Field, fieldClass, Input, Textarea, WarnText } from "./ui";
import { Dialog } from "./Dialog";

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

const chip =
  "h-7 cursor-pointer appearance-none rounded-full border-0 bg-accent/12 px-2.5 text-[13px] font-medium text-accent focus:outline-none focus:ring-1 focus:ring-accent";

export function JobDialog({
  jobId,
  projectId,
  onClose,
}: {
  jobId: string | null;
  projectId: string | null;
  onClose: () => void;
}) {
  const qc = useQueryClient();
  const { data: projects = [] } = useProjects();
  const { data: jobs = [] } = useJobs();
  const { data: agents } = useAgentSettings();
  const agentOptions = useUi((s) => s.agentOptions);
  const existing = jobs.find((j) => j.id === jobId);
  const start: JobSpec = existing ?? {
    name: "",
    prompt: "",
    profileId: agents?.defaultProfile ?? "claude",
    model: null,
    effort: null,
    permissionMode: null,
    schedule: { kind: "days", days: WEEKDAYS, at: "09:00" },
    place: { kind: "fresh", base: null },
    isolation: { kind: "inherit" },
    catchUp: true,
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
  const [project, setProject] = useState(existing?.projectId ?? projectId ?? projects[0]?.id ?? "");
  const [place, setPlace] = useState<JobPlace["kind"]>(start.place.kind);
  const [base, setBase] = useState(start.place.kind === "fresh" ? (start.place.base ?? "") : "");
  const [name, setName] = useState(start.name);
  const [prompt, setPrompt] = useState(start.prompt);
  const [catchUp, setCatchUp] = useState(start.catchUp);
  const [isolation, setIsolation] = useState<ProjectIsolation>(start.isolation);
  const [changingIsolation, setChangingIsolation] = useState<string | null>(null);
  const [more, setMore] = useState(false);
  const [error, setError] = useState<string | null>(null);

  const chosen = projects.find((p) => p.id === project);
  const git = !!chosen && isGit(chosen);
  const keptPath = (git && place === "same" && existing?.worktreePath) || undefined;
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

  const spec = (): JobSpec => ({
    name: name.trim() || prompt.trim().split("\n")[0].slice(0, 60),
    prompt,
    profileId,
    model: model.trim() || null,
    effort: effort.trim() || null,
    permissionMode: permissionMode.trim() || null,
    schedule,
    place: place === "fresh" ? { kind: "fresh", base: base.trim() || null } : { kind: place },
    isolation: ownIsolation ? isolation : { kind: "inherit" },
    catchUp,
  });

  const save = useMutation({
    mutationFn: async (runNow: boolean) => {
      const job = await api.saveJob(existing?.id ?? null, project, spec(), existing?.enabled ?? true);
      if (runNow) await api.runJobNow(job.id);
      return job;
    },
    onSuccess: (_, runNow) => {
      qc.invalidateQueries({ queryKey: keys.jobs });
      if (runNow) toast("The job started. It shows under Jobs.", "info");
      onClose();
    },
    onError: (e) => setError(errorMessage(e)),
  });

  if (changingIsolation && chosen) {
    return (
      <WorktreeEnvironmentDialog project={chosen} path={changingIsolation} onClose={() => setChangingIsolation(null)} />
    );
  }

  return (
    <Dialog
      title={existing ? "Edit job" : "Schedule a job"}
      onClose={onClose}
      width={540}
      footer={
        <>
          <Button onClick={onClose}>Cancel</Button>
          <Button disabled={save.isPending || !project} onClick={() => save.mutate(true)}>
            {existing ? "Save and run now" : "Run once now"}
          </Button>
          <Button variant="primary" disabled={save.isPending || !project} onClick={() => save.mutate(false)}>
            {existing ? "Save" : "Schedule"}
          </Button>
        </>
      }
    >
      <div className="text-[15px] leading-[2.2]">
        <select className={chip} value={when} onChange={(e) => setWhen(e.target.value as When)} aria-label="How often">
          <option value="interval">Every</option>
          <option value="daily">Every day</option>
          <option value="weekdays">Every weekday</option>
          <option value="weekly">Every week on</option>
        </select>{" "}
        {when === "interval" && (
          <select className={chip} value={minutes} onChange={(e) => setMinutes(Number(e.target.value))} aria-label="Interval">
            {[...new Set([...INTERVALS, minutes])]
              .sort((a, b) => a - b)
              .map((m) => (
                <option key={m} value={m}>
                  {intervalName(m)}
                </option>
              ))}
          </select>
        )}
        {when === "weekly" && (
          <select className={chip} value={day} onChange={(e) => setDay(Number(e.target.value))} aria-label="Day">
            {DAY_NAMES.map((d, i) => (
              <option key={d} value={i}>
                {d}
              </option>
            ))}
          </select>
        )}
        {when !== "interval" && (
          <>
            {" at "}
            <input type="time" className={clsx(chip, "w-28")} value={at} onChange={(e) => setAt(e.target.value)} aria-label="Time" />
          </>
        )}
        {", "}
        <select className={chip} value={profileId} onChange={(e) => setProfileId(e.target.value)} aria-label="Agent">
          {profiles.map((p) => (
            <option key={p.id} value={p.id} disabled={!canChat(p)}>
              {p.name}
              {canChat(p) ? "" : " (can't chat)"}
            </option>
          ))}
        </select>{" "}
        <ChipInput value={model} onChange={setModel} placeholder="default model" label="Model" options={models} />{" "}
        <ChipInput value={effort} onChange={setEffort} placeholder="default effort" label="Effort" options={effortLevels} />
        {" works in "}
        <select className={chip} value={project} onChange={(e) => setProject(e.target.value)} aria-label="Project">
          {projects.map((p) => (
            <option key={p.id} value={p.id}>
              {p.name}
            </option>
          ))}
        </select>
        {git && (
          <>
            {", in "}
            <select className={chip} value={place} onChange={(e) => setPlace(e.target.value as JobPlace["kind"])} aria-label="Where">
              <option value="fresh">a fresh worktree</option>
              <option value="same">the same worktree</option>
              <option value="main">the main checkout</option>
            </select>
          </>
        )}
        {", on:"}
      </div>
      <Textarea
        className="font-sans text-[13px]"
        rows={3}
        maxRows={10}
        value={prompt}
        onChange={(e) => setPrompt(e.target.value)}
        placeholder="Update outdated dependencies, run the checks and open a PR if they pass."
      />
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
      <button className="flex items-center gap-1 self-start text-xs text-muted hover:text-fg" onClick={() => setMore((m) => !m)}>
        <ChevronRight size={12} className={clsx("transition-transform", more && "rotate-90")} />
        More options
        {!more && <span className="text-faint">· {catchUp ? "catches up once" : "skips missed runs"}</span>}
      </button>
      {more && (
        <div className="flex flex-col gap-3 rounded-lg border border-line p-3">
          <Field label="Name" note="Shown in the jobs table. Empty uses the prompt's first line.">
            <Input value={name} onChange={(e) => setName(e.target.value)} />
          </Field>
          {git && chosen && place === "fresh" && <BaseField project={chosen} base={base} onChange={setBase} />}
          <Field label="Permission mode" note="Empty asks before risky tools; the run then waits for you.">
            <ChipInput
              value={permissionMode}
              onChange={setPermissionMode}
              placeholder="default"
              label="Permission mode"
              options={options?.permissionModes ?? []}
              className={clsx(fieldClass, "h-8 w-full")}
            />
          </Field>
          {ownIsolation && chosen && <IsolationField project={chosen} value={isolation} onChange={setIsolation} />}
          {!ownIsolation && chosen && !chosen.remote && (
            <WorkspaceIsolation project={chosen} path={keptPath} onChange={setChangingIsolation} />
          )}
          <Checkbox checked={catchUp} onChange={setCatchUp}>
            Run once at start when worki was closed at run time
          </Checkbox>
        </div>
      )}
      {error && <ErrorText>{error}</ErrorText>}
    </Dialog>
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

type Suggestion = { value: string; label?: string };

/** Free text with suggestions: models and effort levels are known only from an agent's last chat. */
function ChipInput({
  value,
  onChange,
  placeholder,
  label,
  options,
  className,
}: {
  value: string;
  onChange: (v: string) => void;
  placeholder: string;
  label: string;
  options: (string | Suggestion)[];
  className?: string;
}) {
  const input = useRef<HTMLInputElement>(null);
  const [at, setAt] = useState<DOMRect | null>(null);
  const [cursor, setCursor] = useState(0);
  const query = value.trim().toLowerCase();
  const all = options.map((o) => (typeof o === "string" ? { value: o } : o));
  const picked = all.some((o) => o.value === value);
  const shown = picked || !query ? all : all.filter((o) => `${o.value} ${o.label ?? ""}`.toLowerCase().includes(query));
  const chars = Math.min(Math.max((value || placeholder).length, 6), 40);

  const pick = (v: string) => {
    onChange(v);
    setAt(null);
  };
  const onKeyDown = (e: KeyboardEvent<HTMLInputElement>) => {
    if (!at || shown.length === 0) return;
    if (e.key === "ArrowDown" || e.key === "ArrowUp") {
      e.preventDefault();
      setCursor((c) => (c + (e.key === "ArrowDown" ? 1 : shown.length - 1)) % shown.length);
    } else if (e.key === "Enter") {
      e.preventDefault();
      pick(shown[Math.min(cursor, shown.length - 1)].value);
    } else if (e.key === "Escape") {
      e.stopPropagation();
      setAt(null);
    }
  };

  return (
    <>
      <input
        ref={input}
        value={value}
        onChange={(e) => {
          onChange(e.target.value);
          setCursor(0);
        }}
        onFocus={() => setAt(input.current?.getBoundingClientRect() ?? null)}
        onBlur={() => setAt(null)}
        onKeyDown={onKeyDown}
        placeholder={placeholder}
        aria-label={label}
        spellCheck={false}
        className={className ?? clsx(chip, "placeholder:text-accent/60")}
        style={className ? undefined : { width: `calc(${chars}ch + 2.5rem)` }}
      />
      {at &&
        shown.length > 0 &&
        createPortal(
          <div
            role="listbox"
            aria-label={label}
            className="fixed z-[60] max-h-64 overflow-y-auto rounded-lg border border-line bg-elevated p-1 text-[13px] shadow-xl"
            style={{ left: at.left, top: at.bottom + 4, minWidth: Math.max(at.width, 260) }}
          >
            {shown.map((o, i) => (
              <button
                key={o.value}
                role="option"
                aria-selected={o.value === value}
                onMouseDown={(e) => e.preventDefault()}
                onClick={() => pick(o.value)}
                onMouseEnter={() => setCursor(i)}
                className={clsx(
                  "flex w-full items-center gap-2 rounded-md px-2 py-1.5 text-left",
                  i === cursor && "bg-selected",
                )}
              >
                <Check size={13} className={clsx("shrink-0 text-accent", o.value !== value && "invisible")} />
                <span className="truncate">{o.label ?? o.value}</span>
                {o.label && o.label !== o.value && <span className="ml-auto pl-3 font-mono text-[11px] text-faint">{o.value}</span>}
              </button>
            ))}
          </div>,
          document.body,
        )}
    </>
  );
}

function IsolationField({
  project,
  value,
  onChange,
}: {
  project: Project;
  value: ProjectIsolation;
  onChange: (v: ProjectIsolation) => void;
}) {
  const projectDefault = useProjectDefaultIsolation(project);
  return (
    <IsolationPicker
      label="Isolation"
      value={value}
      onChange={onChange}
      allowInherit
      inheritName="Project default"
      inheritLabel={projectDefault ? isolationLabel(projectDefault) : undefined}
    />
  );
}

/** A workspace that already exists keeps its own isolation; a job only shows it. */
function WorkspaceIsolation({
  project,
  path,
  onChange,
}: {
  project: Project;
  /** The job's kept worktree; the main checkout or folder when not given. */
  path?: string;
  onChange: (path: string) => void;
}) {
  const { data: worktrees } = useWorktrees(project.id);
  const checkout = worktrees?.find((w) => (path ? w.path === path : w.isMain));
  const current = useEffectiveIsolation(project, checkout);
  if (!checkout) return null;
  const where = path ? "the job's worktree" : isGit(project) ? "the main checkout" : "the folder";
  return (
    <div className="flex flex-col gap-1.5">
      <span className="text-[13px] font-medium text-muted">Isolation</span>
      <div className="flex items-center gap-2 text-[13px]">
        <span className="min-w-0 flex-1 truncate">{current ? isolationLabel(current) : "…"}</span>
        <Button onClick={() => onChange(checkout.path)}>Change…</Button>
      </div>
      <span className="text-xs text-faint">
        Runs use {where}'s isolation. Changing it applies to every session there.
      </span>
    </div>
  );
}
