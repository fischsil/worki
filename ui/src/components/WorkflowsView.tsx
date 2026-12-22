import { useQueryClient } from "@tanstack/react-query";
import clsx from "clsx";
import { Copy, MoreHorizontal, Pencil, Plus, Trash2, Workflow as WorkflowIcon } from "lucide-react";

import { api, errorMessage, type Workflow } from "../lib/api";
import { keys, useWorkflows } from "../lib/queries";
import { useUi } from "../lib/store";
import { plural } from "../lib/text";
import { toast } from "../lib/toast";
import { ChangeWithPrompt, useDraft } from "./ChangeWithPrompt";
import { Menu } from "./Menu";
import { LibraryView } from "./ViewHeader";
import { WorkflowRuns } from "./WorkflowRuns";
import { Button, IconButton } from "./ui";

const ROW = "grid grid-cols-[minmax(0,2fr)_80px_minmax(0,1fr)_28px] items-center gap-3 px-3 py-2";

export function WorkflowsView() {
  const { data: workflows = [], isFetched } = useWorkflows();
  const edit = useUi((s) => s.editWorkflow);
  const qc = useQueryClient();
  const draft = useDraft();

  return (
    <LibraryView
      icon={<WorkflowIcon size={15} className="text-muted" />}
      title="Workflows"
      count={`${plural(workflows.length, "workflow")} · for every project`}
      intro="A workflow is a chain of steps: experts, prompts and your OK. Run it in a worktree now, or let a job run it on a schedule."
      actions={
        <>
          <ChangeWithPrompt
            label="Write with a prompt"
            placeholder="Plan the ticket, implement it, review it and go back to the implementer when the review fails."
            onChange={async (request) => {
              const created = await api.saveWorkflow(null, await draft.workflow(request, null));
              await qc.invalidateQueries({ queryKey: keys.workflows });
              edit(created.id);
            }}
          />
          <Button variant="primary" onClick={() => edit(null)}>
            <Plus size={13} /> New workflow
          </Button>
        </>
      }
    >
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
    </LibraryView>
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
