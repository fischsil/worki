import clsx from "clsx";
import { GitBranchPlus, House, Lightbulb } from "lucide-react";
import { type ReactNode, useState } from "react";

import { defaultProfileOf, isGit, type Project, type Worktree, worktreeLabel } from "../lib/api";
import { useAgentSettings, useProjects, useWorktrees } from "../lib/queries";
import { startSession } from "../lib/store";
import { Dialog } from "./Dialog";
import { NewIdeaDialog } from "./NewIdeaDialog";
import { NewWorktreeDialog } from "./NewWorktreeDialog";
import { Button, Field, Select } from "./ui";
import { environmentShellLabel, useEffectiveIsolation } from "./WorktreeIsolation";

type Place = "worktree" | "main";

const SHELL = "";

/** The phone's New button (ADR 0022): a project, then a new worktree or a tab in its main checkout.
 * Or a new idea first, which then becomes the project; without `initial` it starts there. */
export function MobileNewDialog({ initial, onClose }: { initial?: Project; onClose: () => void }) {
  const { data: projects = [] } = useProjects();
  const [projectId, setProjectId] = useState(initial?.id);
  const [newIdea, setNewIdea] = useState(!initial);
  const [place, setPlace] = useState<Place>("worktree");
  const project = projects.find((p) => p.id === projectId) ?? initial ?? projects[0];
  const { data: worktrees = [] } = useWorktrees(project?.id ?? "");
  const main = worktrees.find((w) => w.isMain);
  const ideaToggle = project && (
    <button
      type="button"
      aria-pressed={newIdea}
      onClick={() => setNewIdea(!newIdea)}
      className={clsx(choiceClass(newIdea), "min-h-11 shrink-0")}
    >
      <Lightbulb size={18} />
      New idea
    </button>
  );

  if (!project || newIdea) {
    return (
      <NewIdeaDialog
        choices={ideaToggle}
        onCreated={(idea) => {
          setProjectId(idea.id);
          setPlace("worktree");
          setNewIdea(false);
        }}
        onClose={onClose}
      />
    );
  }

  const git = isGit(project);
  const choices = (
    <>
      {ideaToggle}
      <Field label="Project">
        <Select value={project.id} onChange={(e) => setProjectId(e.target.value)} className="h-8 w-full">
          {projects.map((p) => (
            <option key={p.id} value={p.id}>
              {p.name}
            </option>
          ))}
        </Select>
      </Field>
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

const choiceClass = (on: boolean) =>
  clsx(
    "flex items-center justify-center gap-1.5 rounded-lg border px-2 py-2.5 text-[14px]",
    on ? "border-accent bg-accent/10 font-semibold text-accent" : "border-line bg-panel text-muted",
  );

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
      className={clsx(choiceClass(on), "min-h-16 min-w-0 flex-1 flex-col")}
    >
      {icon}
      <span className="max-w-full truncate">{children}</span>
    </button>
  );
}
