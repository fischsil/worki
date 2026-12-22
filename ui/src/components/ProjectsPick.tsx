import { Search } from "lucide-react";
import { useRef, useState } from "react";

import type { Project } from "../lib/api";
import { chip } from "./ChipInput";
import { below, FloatingPanel, useAnchor } from "./Floating";
import { Checkbox, Input } from "./ui";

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
      <div className="flex max-h-56 flex-col gap-1 overflow-y-auto px-1 py-1">
        {shown.map((p) => (
          <Checkbox key={p.id} checked={value.includes(p.id)} onChange={() => toggle(p.id)}>
            <span className="truncate text-[13px]">{p.name}</span>
          </Checkbox>
        ))}
        {shown.length === 0 && <p className="py-1 text-xs text-muted">No project matches.</p>}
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
  const ref = useRef<HTMLButtonElement>(null);
  const { anchor, toggle, close } = useAnchor(ref);
  if (inline) return <ProjectList projects={projects} value={value} onChange={onChange} />;
  return (
    <>
      <button
        ref={ref}
        type="button"
        className={chip}
        aria-label="Projects"
        title={value.map((id) => projects.find((p) => p.id === id)?.name).join(", ")}
        onClick={toggle}
      >
        {projectsLabel(projects, value)}
      </button>
      {anchor && (
        <FloatingPanel owner={ref} place={below(anchor, "start")} onClose={close} className="w-64 rounded-lg border border-line bg-elevated p-2 text-[13px] leading-normal shadow-xl">
          <ProjectList projects={projects} value={value} onChange={onChange} />
        </FloatingPanel>
      )}
    </>
  );
}
