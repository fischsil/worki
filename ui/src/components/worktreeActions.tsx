import clsx from "clsx";
import { canReveal, revealItemInDir } from "../lib/native";
import { Copy, FolderOpen, Play, Trash2 } from "lucide-react";

import type { Project, Worktree } from "../lib/api";
import { type DialogState, useUi } from "../lib/store";
import { platform } from "../lib/platform";
import { IconButton } from "./ui";

/** The worktree's secondary actions, shared by the header's and the sidebar's menus. */
export function worktreeActions(
  project: Project,
  worktree: Worktree,
  openDialog: (d: DialogState) => void,
) {
  return [
    {
      label: "Run a workflow…",
      icon: <Play size={13} />,
      onSelect: () => openDialog({ kind: "runWorkflow", projectId: project.id, path: worktree.path }),
    },
    ...(project.remote || !canReveal()
      ? []
      : [{ label: platform.revealLabel, icon: <FolderOpen size={13} />, onSelect: () => revealItemInDir(worktree.path) }]),
    { label: "Copy path", icon: <Copy size={13} />, onSelect: () => navigator.clipboard.writeText(worktree.path) },
    ...(worktree.isMain
      ? []
      : [
          {
            label: "Remove worktree…",
            icon: <Trash2 size={13} />,
            danger: true,
            onSelect: () => openDialog({ kind: "removeWorktree", projectId: project.id, path: worktree.path }),
          },
        ]),
  ];
}

export function RemoveWorktreeButton({
  projectId,
  path,
  name,
  className,
}: {
  projectId: string;
  path: string;
  name: string;
  className?: string;
}) {
  const openDialog = useUi((s) => s.openDialog);
  return (
    <IconButton
      label={`Remove worktree ${name}`}
      className={clsx("text-faint", className)}
      onClick={(e) => {
        e.stopPropagation();
        openDialog({ kind: "removeWorktree", projectId, path });
      }}
    >
      <Trash2 size={17} />
    </IconButton>
  );
}
