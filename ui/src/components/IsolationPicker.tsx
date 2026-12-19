import { Fragment, useState } from "react";

import {
  DEFAULT_AGENT_USER,
  DEFAULT_CONTAINER_IMAGE,
  hasImage,
  type Isolation,
  isolationLabel,
  type Project,
  type ProjectIsolation,
} from "../lib/api";
import { platform } from "../lib/platform";
import { useEnvironmentTemplates, useProjectDefaultIsolation } from "../lib/queries";
import { Field, Input, Select } from "./ui";

type Kind = ProjectIsolation["kind"];

const options: { kind: Kind; label: string; hint: string }[] = [
  { kind: "inherit", label: "Default isolation", hint: "" },
  { kind: "none", label: `This ${platform.host}, not isolated`, hint: "Agents run as you, with full access to your account." },
  {
    kind: "macUser",
    label: "User Isolation",
    hint: platform.isolationHints.macUser,
  },
  {
    kind: "dockerSandbox",
    label: "Docker (sbx)",
    hint: "Each worktree gets its own sandbox, a separate Linux microVM. Needs Docker's sbx.",
  },
  {
    kind: "docker",
    label: "Docker",
    hint: platform.isolationHints.docker,
  },
  {
    kind: "podman",
    label: "Podman",
    hint: platform.isolationHints.podman,
  },
  {
    kind: "appleContainer",
    label: "Apple containers",
    hint: "Each worktree gets its own container in a lightweight VM of its own. Needs Apple's container tool, a Mac with Apple silicon and macOS 26.",
  },
];

export function IsolationPicker<T extends ProjectIsolation>({
  label,
  value,
  onChange,
  allowInherit,
  inheritLabel,
  inheritName = "Default isolation",
}: {
  label: string;
  value: T;
  onChange: (v: T) => void;
  allowInherit?: boolean;
  inheritLabel?: string;
  /** What "inherit" means here: the global default (projects) or the project default (worktrees). */
  inheritName?: string;
}) {
  const visible = options.filter(
    (o) =>
      (allowInherit || o.kind !== "inherit") &&
      (!platform.unavailableIsolations.includes(o.kind) || o.kind === value.kind),
  );
  const current = visible.find((o) => o.kind === value.kind);

  function pick(kind: Kind) {
    if (kind === value.kind) return;
    const next: ProjectIsolation =
      kind === "macUser"
        ? { kind, user: DEFAULT_AGENT_USER }
        : kind === "dockerSandbox"
          ? { kind }
          : hasImage({ kind } as ProjectIsolation)
            ? ({ kind, image: DEFAULT_CONTAINER_IMAGE } as ProjectIsolation)
            : ({ kind } as ProjectIsolation);
    onChange(next as T);
  }

  return (
    <div className="flex flex-col gap-4">
      <Field label={label} hint={current?.hint}>
        <Select
          value={value.kind}
          onChange={(e) => pick(e.target.value as Kind)}
          className="h-8 w-full text-[13px]"
        >
          {visible.map((o) => (
            <Fragment key={o.kind}>
              <option value={o.kind}>
                {o.kind === "inherit" ? (inheritLabel ? `${inheritName} (${inheritLabel})` : inheritName) : o.label}
              </option>
              {o.kind === "inherit" && <hr />}
            </Fragment>
          ))}
        </Select>
      </Field>
      {value.kind === "macUser" && (
        <Field label="User name">
          <Input
            className="h-8 font-mono text-[13px]"
            value={value.user}
            onChange={(e) => onChange({ kind: "macUser", user: e.target.value.trim() } as T)}
          />
        </Field>
      )}
      {hasImage(value) && (
        <Field
          label="Snapshot"
          hint={
            value.image === DEFAULT_CONTAINER_IMAGE
              ? "worki's agent image (Alpine, git, gh, ripgrep, Claude Code), built by Set up below. Saved snapshots are listed too."
              : "A saved snapshot, or any image with bash and git."
          }
        >
          <TemplateSelect
            isolation={value}
            value={value.image}
            fallback={DEFAULT_CONTAINER_IMAGE}
            fallbackLabel={DEFAULT_CONTAINER_IMAGE}
            onChange={(image) => onChange({ kind: value.kind, image: image ?? DEFAULT_CONTAINER_IMAGE } as T)}
          />
        </Field>
      )}
      {value.kind === "dockerSandbox" && (
        <SandboxTemplate
          template={value.template ?? null}
          onChange={(template) => onChange({ kind: "dockerSandbox", template } as T)}
        />
      )}
    </div>
  );
}

function SandboxTemplate({
  template,
  onChange,
}: {
  template: string | null;
  onChange: (template: string | null) => void;
}) {
  return (
    <Field
      label="Snapshot"
      hint="Agents are installed in a worktree's sandbox the first time they start there. Save a snapshot of one to give new worktrees everything installed in it."
    >
      <TemplateSelect
        isolation={{ kind: "dockerSandbox" }}
        value={template}
        fallback={null}
        fallbackLabel="Fresh sandbox"
        onChange={onChange}
      />
    </Field>
  );
}

const OTHER = "\u0000other";

/** Snapshots (images or sbx templates) on this machine, the default, and "Other…" to type a name. */
function TemplateSelect({
  isolation,
  value,
  fallback,
  fallbackLabel,
  onChange,
}: {
  isolation: Isolation;
  value: string | null;
  fallback: string | null;
  fallbackLabel: string;
  onChange: (value: string | null) => void;
}) {
  const { data: found = [], isFetching } = useEnvironmentTemplates(isolation);
  const listed = [...new Set([...found, ...(value && value !== fallback ? [value] : [])])].filter(
    (t) => t !== fallback,
  );
  const [typing, setTyping] = useState(false);
  const key = value ?? "";
  return (
    <span className="flex min-w-0 flex-col gap-2">
      <Select
        value={typing ? OTHER : key}
        onChange={(e) => {
          const picked = e.target.value;
          setTyping(picked === OTHER);
          if (picked !== OTHER) onChange(picked === "" ? fallback : picked);
        }}
        className="h-8 w-full font-mono text-[13px]"
      >
        <option value={fallback ?? ""}>{fallbackLabel}</option>
        {listed.map((t) => (
          <option key={t} value={t}>
            {t}
          </option>
        ))}
        <option value={OTHER}>{isFetching && found.length === 0 ? "Loading…" : "Other…"}</option>
      </Select>
      {typing && (
        <Input
          autoFocus
          className="h-8 font-mono text-[13px]"
          placeholder="name:tag"
          onBlur={(e) => {
            const v = e.target.value.trim();
            if (v) onChange(v);
            setTyping(false);
          }}
          onKeyDown={(e) => e.key === "Enter" && (e.target as HTMLInputElement).blur()}
        />
      )}
    </span>
  );
}

/** The picker for a worktree, which starts from its project's default. */
export function IsolationField({
  project,
  label = "Isolation",
  value,
  onChange,
}: {
  project: Project;
  label?: string;
  value: ProjectIsolation;
  onChange: (v: ProjectIsolation) => void;
}) {
  const projectDefault = useProjectDefaultIsolation(project);
  return (
    <IsolationPicker
      label={label}
      value={value}
      onChange={onChange}
      allowInherit
      inheritName="Project default"
      inheritLabel={projectDefault ? isolationLabel(projectDefault) : undefined}
    />
  );
}
