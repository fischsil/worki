import { useQueryClient } from "@tanstack/react-query";
import clsx from "clsx";
import { Copy, MoreHorizontal, Pencil, Plus, Trash2, Workflow as WorkflowIcon } from "lucide-react";

import { api, errorMessage, type Workflow } from "../lib/api";
import { keys, useWorkflows } from "../lib/queries";
import { useUi } from "../lib/store";
import { plural } from "../lib/text";
import { toast } from "../lib/toast";
import { ChangeWithPrompt, useDraftWorkflow } from "./ChangeWithPrompt";
import { Menu } from "./Menu";
import { WorkflowRuns } from "./WorkflowRuns";
import { Button, IconButton } from "./ui";

const ROW = "grid grid-cols-[minmax(0,2fr)_80px_minmax(0,1fr)_28px] items-center gap-3 px-3 py-2";

export function WorkflowsView() {
  const { data: workflows = [], isFetched } = useWorkflows();
  const edit = useUi((s) => s.editWorkflow);
  const qc = useQueryClient();
  const draftWorkflow = useDraftWorkflow();

  return (
    <div className="main-view flex h-full flex-col">
      <header data-tauri-drag-region className="main-view-header flex h-13 shrink-0 items-center gap-3 border-b border-line bg-bar px-5">
        <WorkflowIcon size={15} className="text-muted" />
        <h1 className="text-[14px] font-semibold">Workflows</h1>
        <span className="text-xs text-muted">{plural(workflows.length, "workflow")} · for every project</span>
        <span className="ml-auto" />
        <ChangeWithPrompt
          label="Write with a prompt"
          placeholder="Plan the ticket, implement it, review it and go back to the implementer when the review fails."
          onChange={async (request, worktreePath) => {
            const created = await api.saveWorkflow(null, await draftWorkflow(request, null, worktreePath));
            await qc.invalidateQueries({ queryKey: keys.workflows });
            edit(created.id);
          }}
        />
        <Button variant="primary" onClick={() => edit(null)}>
          <Plus size={13} /> New workflow
        </Button>
      </header>
      <div className="pane flex min-h-0 flex-1 flex-col gap-3 overflow-y-auto px-5 py-4 text-[13px]">
        <p className="max-w-[720px] text-xs text-muted">
          A workflow is a chain of steps: experts, prompts and your OK. Run it in a worktree now, or let a job run it on a schedule.
        </p>
        {isFetched && workflows.length === 0 ? (
          <p className="py-10 text-center text-muted">No workflows yet.</p>
        ) : (
          <div role="table" className="flex flex-col divide-y divide-line rounded-lg border border-line">
            <div role="row" className={clsx(ROW, "rounded-t-lg bg-panel/60 text-[11px] font-medium text-faint")}>
              <span>Workflow</span>
              <span>Steps</span>
              <span>File</span>
              <span />
            </div>
            {workflows.map((w) => (
              <WorkflowRow key={w.id} workflow={w} onEdit={() => edit(w.id)} />
            ))}
          </div>
        )}
        <WorkflowRuns />
      </div>
    </div>
  );
}

function WorkflowRow({ workflow, onEdit }: { workflow: Workflow; onEdit: () => void }) {
  const qc = useQueryClient();
  const edit = useUi((s) => s.editWorkflow);
  const act = async (action: () => Promise<unknown>) => {
    try {
      await action();
      await qc.invalidateQueries({ queryKey: keys.workflows });
    } catch (e) {
      toast(errorMessage(e), "error");
    }
  };
  const duplicate = () =>
    act(async () => {
      const { name, steps } = workflow;
      const copy = await api.saveWorkflow(null, { name: `${name} copy`, steps });
      edit(copy.id);
    });

  return (
    <div role="row" tabIndex={0} onClick={onEdit} onKeyDown={(e) => e.key === "Enter" && onEdit()} className={clsx(ROW, "cursor-pointer hover:bg-hover")}>
      <span className="truncate font-semibold">{workflow.name}</span>
      <span className="text-muted">{workflow.steps.length}</span>
      <span className="truncate font-mono text-[11px] text-faint">{workflow.id}.yaml</span>
      <span onClick={(e) => e.stopPropagation()}>
        <Menu
          trigger={(t) => (
            <IconButton label="Workflow actions" onClick={t}>
              <MoreHorizontal size={14} />
            </IconButton>
          )}
          items={[
            { label: "Edit", icon: <Pencil size={13} />, onSelect: onEdit },
            { label: "Duplicate", icon: <Copy size={13} />, onSelect: duplicate },
            { label: "Delete", icon: <Trash2 size={13} />, danger: true, onSelect: () => act(() => api.deleteWorkflow(workflow.id)) },
          ]}
        />
      </span>
    </div>
  );
}
