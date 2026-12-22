import clsx from "clsx";
import { Check, Search } from "lucide-react";
import { useEffect, useRef, useState } from "react";

import type { Project } from "../lib/api";
import { chip } from "./ChipInput";
import { Input } from "./ui";

export function projectsLabel(projects: Project[], ids: string[]): string {
  if (ids.length === 0) return "pick projects";
  if (ids.length === 1) return projects.find((p) => p.id === ids[0])?.name ?? "1 project";
  return `${ids.length} projects`;
}

function ProjectList({
  projects,
  value,
  onChange,
}: {
  projects: Project[];
  value: string[];
  onChange: (ids: string[]) => void;
}) {
  const [query, setQuery] = useState("");
  const shown = projects.filter((p) => p.name.toLowerCase().includes(query.toLowerCase()));
  const toggle = (id: string) =>
    onChange(value.includes(id) ? value.filter((v) => v !== id) : projects.map((p) => p.id).filter((p) => p === id || value.includes(p)));
  return (
    <div className="flex flex-col gap-1">
      <div className="relative">
        <Search size={13} className="absolute top-2 left-2 text-faint" />
        <Input autoFocus className="pl-7" placeholder="Search projects" value={query} onChange={(e) => setQuery(e.target.value)} />
      </div>
      <div className="flex max-h-56 flex-col overflow-y-auto">
        {shown.map((p) => (
          <button
            key={p.id}
            type="button"
            className="flex items-center gap-2 rounded px-2 py-1.5 text-left text-[13px] hover:bg-hover"
            onClick={() => toggle(p.id)}
          >
            <span
              className={clsx(
                "flex size-4 shrink-0 items-center justify-center rounded border",
                value.includes(p.id) ? "border-accent bg-accent text-white" : "border-line",
              )}
            >
              {value.includes(p.id) && <Check size={11} />}
            </span>
            <span className="truncate">{p.name}</span>
          </button>
        ))}
        {shown.length === 0 && <p className="px-2 py-2 text-xs text-muted">No project matches.</p>}
      </div>
      <p className="px-1 text-[11px] text-faint">The job runs in each project on its own.</p>
    </div>
  );
}

/** The projects a job runs in: a chip that opens a searchable list. */
export function ProjectsPick({
  projects,
  value,
  onChange,
  inline,
}: {
  projects: Project[];
  value: string[];
  onChange: (ids: string[]) => void;
  inline?: boolean;
}) {
  const [open, setOpen] = useState(false);
  const ref = useRef<HTMLSpanElement>(null);
  useEffect(() => {
    if (!open) return;
    const close = (e: MouseEvent) => {
      if (!ref.current?.contains(e.target as Node)) setOpen(false);
    };
    document.addEventListener("mousedown", close);
    return () => document.removeEventListener("mousedown", close);
  }, [open]);

  if (inline) return <ProjectList projects={projects} value={value} onChange={onChange} />;
  return (
    <span ref={ref} className="relative inline-block">
      <button
        type="button"
        className={chip}
        aria-label="Projects"
        title={value.map((id) => projects.find((p) => p.id === id)?.name).join(", ")}
        onClick={() => setOpen(!open)}
      >
        {projectsLabel(projects, value)}
      </button>
      {open && (
        <div className="absolute top-full left-0 z-50 mt-1 w-64 rounded-lg border border-line bg-panel p-2 text-[13px] leading-normal shadow-lg">
          <ProjectList projects={projects} value={value} onChange={onChange} />
        </div>
      )}
    </span>
  );
}
