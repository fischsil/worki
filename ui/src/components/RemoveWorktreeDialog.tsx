import { useQueryClient } from "@tanstack/react-query";
import { useState } from "react";

import { api, errorMessage, type Project, type SessionInfo, type Worktree, worktreeLabel } from "../lib/api";
import { keys, useSessions, useWorktrees, useWorktreeStatus } from "../lib/queries";
import { useUi } from "../lib/store";
import { plural } from "../lib/text";
import { toast } from "../lib/toast";
import { sessionState } from "./ActivityDot";
import { Button, Checkbox, WarnText } from "./ui";
import { Dialog } from "./Dialog";

export function RemoveWorktreeDialog({
  project,
  path,
  onClose,
}: {
  project: Project;
  path: string;
  onClose: () => void;
}) {
  const { data: worktrees } = useWorktrees(project.id);
  const worktree = worktrees?.find((w) => w.path === path);
  return worktree ? <RemoveWorktreeForm project={project} worktree={worktree} onClose={onClose} /> : null;
}

function RemoveWorktreeForm({
  project,
  worktree,
  onClose,
}: {
  project: Project;
  worktree: Worktree;
  onClose: () => void;
}) {
  const qc = useQueryClient();
  const { selectedWorktreePath, select, closeMobileWorktree } = useUi();
  const { data: sessions = [] } = useSessions();
  const active = sessions.filter(
    (s) => s.worktreePath === worktree.path && ["working", "waiting"].includes(sessionState(s)),
  ).length;
  const { data: status } = useWorktreeStatus(worktree.path);
  const dirty = status?.changedFiles.length ?? 0;

  const [deleteBranch, setDeleteBranch] = useState(true);
  const [force, setForce] = useState(true);

  async function remove() {
    if (selectedWorktreePath === worktree.path) {
      select(project.id, project.repoPath);
      closeMobileWorktree();
    }
    onClose();
    qc.setQueryData<SessionInfo[]>(keys.sessions, (old) => old?.filter((s) => s.worktreePath !== worktree.path));
    try {
      await api.removeWorktree(project.id, { path: worktree.path, force, deleteBranch: deleteBranch && !!worktree.branch });
    } catch (e) {
      toast(`Couldn't remove ${worktreeLabel(worktree)}: ${errorMessage(e)}`);
    } finally {
      qc.invalidateQueries({ queryKey: keys.sessions });
      qc.invalidateQueries({ queryKey: keys.worktrees(project.id) });
      qc.invalidateQueries({ queryKey: keys.branches(project.id) });
    }
  }

  return (
    <Dialog
      title="Remove worktree"
      onClose={onClose}
      footer={
        <>
          <Button variant="ghost" onClick={onClose}>
            Cancel
          </Button>
          <Button variant="danger" onClick={remove} disabled={dirty > 0 && !force}>
            Remove
          </Button>
        </>
      }
    >
      <p className="leading-relaxed">
        Remove <span className="font-semibold">{worktreeLabel(worktree)}</span> from{" "}
        <span className="font-semibold">{project.name}</span>?
        <span className="selectable mt-1 block font-mono text-xs text-muted">{worktree.path}</span>
      </p>
      <p className="text-xs text-muted">The agents' conversations that worki knows in it are deleted too.</p>
      {active > 0 && <WarnText>{plural(active, "agent")} still at work here will be stopped.</WarnText>}
      {dirty > 0 && (
        <WarnText>
          This worktree has {dirty} uncommitted {dirty === 1 ? "change" : "changes"} that will be lost.
        </WarnText>
      )}
      {worktree.branch && (
        <Checkbox checked={deleteBranch} onChange={setDeleteBranch}>
          Also delete branch <span className="font-mono text-xs">{worktree.branch}</span>
        </Checkbox>
      )}
      <Checkbox checked={force} onChange={setForce}>
        <span className="flex flex-col gap-0.5">
          <span>Force</span>
          <span className="text-xs text-faint">Discard uncommitted changes and delete unmerged branches.</span>
        </span>
      </Checkbox>
    </Dialog>
  );
}
