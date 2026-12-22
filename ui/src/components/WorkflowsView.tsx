import { useQueryClient } from "@tanstack/react-query";
import clsx from "clsx";
import { Activity, Copy, MoreHorizontal, PanelLeftClose, PanelLeftOpen, Plus, Trash2, Workflow as WorkflowIcon } from "lucide-react";
import { type ReactNode, useState } from "react";

import { api, errorMessage, type Workflow } from "../lib/api";
import { keys, useWorkflowRuns, useWorkflows } from "../lib/queries";
import { NEW_WORKFLOW, useUi } from "../lib/store";
import { plural } from "../lib/text";
import { toast } from "../lib/toast";
import { ChangeWithPrompt, useDraft } from "./ChangeWithPrompt";
import { Menu } from "./Menu";
import { IconButton } from "./ui";
import { ViewHeader } from "./ViewHeader";
import { WorkflowEditor } from "./WorkflowEditor";
import { WorkflowRuns } from "./WorkflowRuns";

/** Workflows on one screen: the list on the left, then the runs or the open workflow. */
export function WorkflowsView() {
  const editing = useUi((s) => s.editingWorkflow);
  const [listOpen, setListOpen] = useState(true);
  const list = listOpen && <WorkflowList onCollapse={() => setListOpen(false)} />;
  const expand = !listOpen && (
    <IconButton label="Show the workflows" onClick={() => setListOpen(true)}>
      <PanelLeftOpen size={14} />
    </IconButton>
  );
  if (editing !== null) return <WorkflowEditor list={list} expand={expand} />;
  return <RunsPage list={list} expand={expand} />;
}

function RunsPage({ list, expand }: { list: ReactNode; expand: ReactNode }) {
  const { data: runs = [] } = useWorkflowRuns();
  return (
    <div className="main-view flex h-full flex-col">
      <ViewHeader icon={expand || <WorkflowIcon size={15} className="text-muted" />} title="Workflow runs" count={plural(runs.length, "run")} />
      <div className="main-view-panes flex min-h-0 flex-1 text-[13px]">
        {list}
        <div className="pane flex min-w-0 flex-1 flex-col gap-3 overflow-y-auto px-5 py-4">
          <p className="max-w-[720px] text-xs text-muted">
            A workflow is a chain of steps: experts, prompts and your OK. Run it in a worktree now, or let a job run it on a schedule.
          </p>
          {runs.length === 0 ? <p className="py-10 text-center text-muted">No runs yet.</p> : <WorkflowRuns />}
        </div>
      </div>
    </div>
  );
}

const ITEM = "flex w-full items-center gap-2 rounded-md px-2.5 py-1.5 text-left";

function WorkflowList({ onCollapse }: { onCollapse: () => void }) {
  const { data: workflows = [] } = useWorkflows();
  const editing = useUi((s) => s.editingWorkflow);
  const edit = useUi((s) => s.editWorkflow);
  const openPage = useUi((s) => s.openPage);
  const qc = useQueryClient();
  const draft = useDraft();
  const item = (current: boolean) => clsx(ITEM, current ? "bg-selected" : "hover:bg-hover");

  return (
    <aside className="pane flex w-60 shrink-0 flex-col">
      <div className="flex items-center gap-1 border-b border-line px-2 py-1.5">
        <ChangeWithPrompt
          label="Write"
          placeholder="Plan the ticket, implement it, review it and go back to the implementer when the review fails."
          onChange={async (request) => {
            const created = await api.saveWorkflow(null, await draft.workflow(request, null));
            await qc.invalidateQueries({ queryKey: keys.workflows });
            edit(created.id);
          }}
        />
        <IconButton label="New workflow" onClick={() => edit(null)}>
          <Plus size={14} />
        </IconButton>
        <span className="flex-1" />
        <IconButton label="Hide the workflows" onClick={onCollapse}>
          <PanelLeftClose size={14} />
        </IconButton>
      </div>
      <div role="list" className="flex min-h-0 flex-1 flex-col gap-0.5 overflow-y-auto p-1.5 text-[13px]">
        <button role="listitem" aria-current={editing === null} onClick={() => openPage("workflows")} className={item(editing === null)}>
          <Activity size={13} className="text-muted" /> Runs
        </button>
        {workflows.map((w) => (
          <WorkflowItem key={w.id} workflow={w} className={item(editing === w.id)} current={editing === w.id} />
        ))}
        {editing === NEW_WORKFLOW && <span className={item(true)}>New workflow</span>}
        {workflows.length === 0 && <p className="px-2.5 py-3 text-xs text-muted">No workflows yet.</p>}
      </div>
    </aside>
  );
}

function WorkflowItem({ workflow, className, current }: { workflow: Workflow; className: string; current: boolean }) {
  const qc = useQueryClient();
  const edit = useUi((s) => s.editWorkflow);
  const openPage = useUi((s) => s.openPage);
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
      const copy = await api.saveWorkflow(null, { name: `${workflow.name} copy`, steps: workflow.steps });
      edit(copy.id);
    });
  const remove = () =>
    act(async () => {
      await api.deleteWorkflow(workflow.id);
      if (current) openPage("workflows");
    });

  return (
    <div role="listitem" aria-current={current} className={clsx("group", className)}>
      <button onClick={() => edit(workflow.id)} className="flex min-w-0 flex-1 flex-col text-left">
        <span className="truncate font-semibold">{workflow.name}</span>
        <span className="truncate text-[11px] text-muted">{plural(workflow.steps.length, "step")}</span>
      </button>
      <Menu
        trigger={(t) => (
          <IconButton label="Workflow actions" onClick={t} className="opacity-0 group-hover:opacity-100 focus-visible:opacity-100">
            <MoreHorizontal size={14} />
          </IconButton>
        )}
        items={[
          { label: "Duplicate", icon: <Copy size={13} />, onSelect: duplicate },
          { label: "Delete", icon: <Trash2 size={13} />, danger: true, onSelect: remove },
        ]}
      />
    </div>
  );
}
