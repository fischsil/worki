import { useState } from "react";

import type { Project, ProjectFiles } from "../lib/api";
import { plural } from "../lib/text";
import { NestedDialog } from "./Dialog";
import { Button, Checkbox } from "./ui";

export function RemoveProjectDialog({
  project,
  files,
  onRemove,
  onClose,
}: {
  project: Project;
  files: ProjectFiles | null;
  onRemove: (deleteFiles: boolean) => void;
  onClose: () => void;
}) {
  const [deleteFiles, setDeleteFiles] = useState(false);
  return (
    <NestedDialog
      title="Remove project"
      onClose={onClose}
      footer={
        <>
          <Button variant="ghost" autoFocus onClick={onClose}>
            Cancel
          </Button>
          <Button variant="danger" onClick={() => onRemove(deleteFiles)}>
            {deleteFiles ? "Remove and delete" : "Remove"}
          </Button>
        </>
      }
    >
      <p className="leading-relaxed">
        Remove <span className="font-semibold">{project.name}</span> from worki? Its sessions are closed, its containers
        and sandboxes deleted and agent-user access removed.
      </p>
      {files ? (
        <Checkbox checked={deleteFiles} onChange={setDeleteFiles}>
          <span className="flex min-w-0 flex-col gap-0.5">
            <span>Also move its files to the Trash</span>
            <span className="selectable font-mono text-xs break-all text-muted">{files.folder}</span>
            {files.worktrees.length > 0 && (
              <span className="text-xs text-muted">and {plural(files.worktrees.length, "worktree")}</span>
            )}
          </span>
        </Checkbox>
      ) : (
        <p className="leading-relaxed">The repository and its worktrees stay on disk.</p>
      )}
    </NestedDialog>
  );
}
