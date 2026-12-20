import { useQueryClient } from "@tanstack/react-query";
import { LoaderCircle } from "lucide-react";
import { type ReactNode, useState } from "react";

import { api } from "../lib/api";
import { useNarrow } from "../lib/narrow";
import { keys } from "../lib/queries";
import { useUi } from "../lib/store";
import { useAsyncAction } from "../lib/useAsyncAction";
import { Dialog } from "./Dialog";
import { Button, ErrorText, Field, Input } from "./ui";

export function NewProjectDialog({
  choices,
  onClose,
}: {
  choices?: ReactNode;
  onClose: () => void;
}) {
  const qc = useQueryClient();
  const narrow = useNarrow();
  const select = useUi((s) => s.select);
  const [name, setName] = useState("");
  const { busy, error, run } = useAsyncAction();
  const ready = !!name.trim() && !busy;

  function create() {
    if (!ready) return;
    run(async () => {
      const project = await api.createProject(name);
      await qc.invalidateQueries({ queryKey: keys.projects });
      select(project.id, project.repoPath);
      onClose();
    });
  }

  return (
    <Dialog
      title="New"
      onClose={onClose}
      footer={
        <>
          {!narrow && (
            <Button variant="ghost" onClick={onClose}>
              Cancel
            </Button>
          )}
          <Button variant="primary" className={narrow ? "flex-1" : undefined} onClick={create} disabled={!ready}>
            {busy && <LoaderCircle size={13} className="animate-spin" />}
            {busy ? "Creating…" : "Create"}
          </Button>
        </>
      }
    >
      {choices}
      <Field label="Name" note="A new, empty git repository in ~/worki.">
        <Input
          autoFocus
          value={name}
          onChange={(e) => setName(e.target.value)}
          onKeyDown={(e) => e.key === "Enter" && create()}
          placeholder="Photo map"
        />
      </Field>
      <ErrorText>{error}</ErrorText>
    </Dialog>
  );
}
