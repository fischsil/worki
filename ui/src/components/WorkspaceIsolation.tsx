import { isGit, isolationLabel, type Project } from "../lib/api";
import { useWorktrees } from "../lib/queries";
import { Button } from "./ui";
import { useEffectiveIsolation } from "./WorktreeIsolation";

/** A workspace that already exists keeps its own isolation; a job only shows it. */
export function WorkspaceIsolation({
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
