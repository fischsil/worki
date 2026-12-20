import clsx from "clsx";
import { GitBranchPlus, House } from "lucide-react";
import { type ReactNode, useState } from "react";

import { defaultProfileOf, isGit, type Project, type Worktree, worktreeLabel } from "../lib/api";
import { useAgentSettings, useProjects, useWorktrees } from "../lib/queries";
import { startSession } from "../lib/store";
import { Dialog } from "./Dialog";
import { NewProjectDialog } from "./NewProjectDialog";
import { NewWorktreeDialog } from "./NewWorktreeDialog";
import { Segmented } from "./Segmented";
import { Button, Field, Select } from "./ui";
import { environmentShellLabel, useEffectiveIsolation } from "./WorktreeIsolation";

type Place = "worktree" | "main";

const SOURCES = [
  { value: false, label: "Existing project" },
  { value: true, label: "New" },
];

const SHELL = "";

/** The phone's New button (ADR 0022): a new worktree or a tab in the main
 * checkout of an existing project, or a new project. Without `initial` it starts with the latter. */
export function MobileNewDialog({ initial, onClose }: { initial?: Project; onClose: () => void }) {
  const { data: projects = [] } = useProjects();
  const [projectId, setProjectId] = useState(initial?.id);
  const [newProject, setNewProject] = useState(!initial);
  const [place, setPlace] = useState<Place>("worktree");
  const project = projects.find((p) => p.id === projectId) ?? initial ?? projects[0];
  const { data: worktrees = [] } = useWorktrees(project?.id ?? "");
  const main = worktrees.find((w) => w.isMain);
  const source = <Segmented choices={SOURCES} value={newProject} onChange={setNewProject} />;

  if (!project || newProject) {
    return <NewProjectDialog choices={project && source} onClose={onClose} />;
  }

  const git = isGit(project);
  const choices = (
    <>
      <div className="flex flex-col gap-2">
        {source}
        <Select
          aria-label="Project"
          value={project.id}
          onChange={(e) => setProjectId(e.target.value)}
          className="h-8 w-full"
        >
          {projects.map((p) => (
            <option key={p.id} value={p.id}>
              {p.name}
            </option>
          ))}
        </Select>
      </div>
      {git && (
        <div role="radiogroup" aria-label="Where" className="flex gap-2">
          <PlaceButton icon={<GitBranchPlus size={18} />} on={place === "worktree"} onClick={() => setPlace("worktree")}>
            New worktree
          </PlaceButton>
          <PlaceButton icon={<House size={18} />} on={place === "main"} onClick={() => setPlace("main")}>
            Tab on {main ? worktreeLabel(main) : project.defaultBase}
          </PlaceButton>
        </div>
      )}
    </>
  );

  return git && place === "worktree" ? (
    <NewWorktreeDialog key={project.id} project={project} choices={choices} onClose={onClose} />
  ) : (
    <MainTabDialog key={project.id} project={project} main={main} choices={choices} onClose={onClose} />
  );
}

function MainTabDialog({
  project,
  main,
  choices,
  onClose,
}: {
  project: Project;
  main: Worktree | undefined;
  choices: ReactNode;
  onClose: () => void;
}) {
  const { data: agents } = useAgentSettings();
  const shellLabel = environmentShellLabel(useEffectiveIsolation(project, main));
  const [picked, setPicked] = useState<string | null>(null);
  const agent = picked ?? defaultProfileOf(agents)?.id ?? SHELL;

  function open() {
    if (!main) return;
    onClose();
    startSession(project.id, main.path, agent || null);
  }

  return (
    <Dialog
      title="New"
      onClose={onClose}
      footer={
        <Button variant="primary" className="flex-1" onClick={open} disabled={!main || !agents}>
          Open tab
        </Button>
      }
    >
      {choices}
      <Field
        label="Agent"
        note={isGit(project) ? "Works in the main checkout itself, not in a separate copy." : "Works in the folder itself."}
      >
        <Select value={agent} onChange={(e) => setPicked(e.target.value)} className="h-8 w-full">
          {agents?.profiles.map((p) => (
            <option key={p.id} value={p.id}>
              {p.name}
            </option>
          ))}
          <option value={SHELL}>{shellLabel}</option>
        </Select>
      </Field>
    </Dialog>
  );
}

function PlaceButton({
  icon,
  on,
  onClick,
  children,
}: {
  icon: ReactNode;
  on: boolean;
  onClick: () => void;
  children: ReactNode;
}) {
  return (
    <button
      type="button"
      role="radio"
      aria-checked={on}
      onClick={onClick}
      className={clsx(
        "flex min-h-16 min-w-0 flex-1 flex-col items-center justify-center gap-1.5 rounded-lg border px-2 py-2.5 text-[14px]",
        on ? "border-accent bg-accent/10 font-semibold text-accent" : "border-line bg-panel text-muted",
      )}
    >
      {icon}
      <span className="max-w-full truncate">{children}</span>
    </button>
  );
}
