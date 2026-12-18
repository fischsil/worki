import { canReveal, revealItemInDir } from "../lib/native";
import { Copy, FolderOpen, Trash2 } from "lucide-react";

import type { Project, Worktree } from "../lib/api";
import type { DialogState } from "../lib/store";
import { platform } from "../lib/platform";

/** The worktree's secondary actions, shared by the header's and the sidebar's menus. */
export function worktreeActions(
  project: Project,
  worktree: Worktree,
  openDialog: (d: DialogState) => void,
) {
  return [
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
