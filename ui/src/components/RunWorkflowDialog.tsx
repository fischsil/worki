import { useQueryClient } from "@tanstack/react-query";
import { useState } from "react";

import { api } from "../lib/api";
import { keys, useWorkflows } from "../lib/queries";
import { useUi } from "../lib/store";
import { useAsyncAction } from "../lib/useAsyncAction";
import { Dialog } from "./Dialog";
import { Button, ErrorText, Field, Select, Textarea } from "./ui";

export function RunWorkflowDialog({ projectId, path, onClose }: { projectId: string; path: string; onClose: () => void }) {
  const qc = useQueryClient();
  const openPage = useUi((s) => s.openPage);
  const editWorkflow = useUi((s) => s.editWorkflow);
  const { data: workflows = [] } = useWorkflows();
  const [workflowId, setWorkflowId] = useState("");
  const [input, setInput] = useState("");
  const { busy, error, run } = useAsyncAction();
  const chosen = workflowId || workflows[0]?.id || "";
  const start = () =>
    run(async () => {
      await api.runWorkflow(projectId, path, chosen, input);
      await qc.invalidateQueries({ queryKey: keys.workflowRuns });
      onClose();
      openPage("workflows");
    });

  return (
    <Dialog
      title="Run a workflow"
      onClose={onClose}
      footer={
        <>
          <Button onClick={onClose}>Cancel</Button>
          <Button variant="primary" disabled={busy || !chosen} onClick={start}>
            Run
          </Button>
        </>
      }
    >
      {workflows.length === 0 ? (
        <p className="text-[13px] text-muted">
          There is no workflow yet.{" "}
          <button
            className="text-accent hover:underline"
            onClick={() => {
              onClose();
              editWorkflow(null);
            }}
          >
            Create one
          </button>
        </p>
      ) : (
        <div className="flex flex-col gap-3 text-[13px]">
          <Field label="Workflow">
            <Select value={chosen} onChange={(e) => setWorkflowId(e.target.value)}>
              {workflows.map((w) => (
                <option key={w.id} value={w.id}>
                  {w.name}
                </option>
              ))}
            </Select>
          </Field>
          <Field label="Input" hint="Given to every step, for example the ticket to work on.">
            <Textarea rows={3} value={input} placeholder="Optional" onChange={(e) => setInput(e.target.value)} />
          </Field>
          <p className="text-xs text-muted">
            It runs in <span className="font-mono">{path.split("/").pop()}</span>. Each step is a new chat there.
          </p>
          {error && <ErrorText>{error}</ErrorText>}
        </div>
      )}
    </Dialog>
  );
}
