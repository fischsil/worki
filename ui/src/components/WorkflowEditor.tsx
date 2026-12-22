import { useQueryClient } from "@tanstack/react-query";
import clsx from "clsx";
import { Check, Workflow as WorkflowIcon, X } from "lucide-react";
import { type ReactNode, useEffect, useRef, useState } from "react";

import { api, errorMessage, promptStep, type TaskStep, type WorkflowSpec, type WorkflowStep } from "../lib/api";
import { keys, useAgentSettings, useExperts, useWorkflows } from "../lib/queries";
import { useUi } from "../lib/store";
import { toast } from "../lib/toast";
import { ChangeWithPrompt, useDraft } from "./ChangeWithPrompt";
import { ResizablePane } from "./ResizeHandle";
import { Segmented } from "./Segmented";
import { StepInspector } from "./StepInspector";
import { type NewStep, type Selection, WHOLE_WORKFLOW, WorkflowGraph } from "./WorkflowGraph";
import { Button, Input, Textarea } from "./ui";
import { BarActions, PaneBar, ViewHeader } from "./ViewHeader";

type Mode = "visual" | "yaml" | "both";

export function WorkflowEditor({ list }: { list: ReactNode }) {
  const id = useUi((s) => s.editingWorkflow);
  const { data: workflows, isFetched } = useWorkflows();
  const existing = workflows?.find((w) => w.id === id);
  if (id && !isFetched) return null;
  return <Editor key={id ?? "new"} id={existing?.id ?? null} start={existing ?? { name: "", steps: [] }} list={list} />;
}

function Editor({ id, start, list }: { id: string | null; start: WorkflowSpec } & { list: ReactNode }) {
  const qc = useQueryClient();
  const openPage = useUi((s) => s.openPage);
  const editWorkflow = useUi((s) => s.editWorkflow);
  const { data: experts = [] } = useExperts();
  const draft = useDraft();
  const { data: agents } = useAgentSettings();
  const [spec, setSpec] = useState<WorkflowSpec>({ name: start.name, steps: start.steps });
  const [selected, setSelected] = useState<Selection>(WHOLE_WORKFLOW);
  const [mode, setMode] = useState<Mode>("visual");
  const [yaml, setYaml] = useState("");
  const [yamlError, setYamlError] = useState<string | null>(null);
  const typed = useRef(false);

  useEffect(() => {
    if (typed.current) {
      typed.current = false;
      return;
    }
    let live = true;
    api.workflowYaml(spec).then((text) => live && (setYaml(text), setYamlError(null)), () => {});
    return () => {
      live = false;
    };
  }, [spec]);

  const typeYaml = (text: string) => {
    setYaml(text);
    api.parseWorkflowYaml(text).then(
      (parsed) => {
        typed.current = true;
        setYamlError(null);
        setSpec(parsed);
      },
      (e) => setYamlError(errorMessage(e)),
    );
  };

  const task = (kind: TaskStep["kind"], expert = experts[0]?.id ?? ""): TaskStep =>
    kind === "prompt" ? promptStep(agents?.defaultProfile ?? "claude") : { kind, expert, input: "", onFailure: { kind: "stop" } };

  const add = (at: number, kind: NewStep) => {
    const readOnly = experts.filter((e) => e.permission === "read only");
    const step: WorkflowStep =
      kind === "waitForMe"
        ? { kind }
        : kind === "parallel"
          ? { kind, steps: [task("expert", readOnly[0]?.id), task("expert", readOnly[1]?.id ?? experts[0]?.id)], onFailure: { kind: "stop" } }
          : task(kind);
    const steps = [...spec.steps.slice(0, at), step, ...spec.steps.slice(at)].map((s, i): WorkflowStep =>
      i > at && s.kind !== "waitForMe" && s.onFailure.kind === "backTo" && s.onFailure.step > at
        ? { ...s, onFailure: { ...s.onFailure, step: s.onFailure.step + 1 } }
        : s,
    );
    setSpec({ ...spec, steps });
    setSelected({ step: at, branch: null });
  };

  const addBranch = (at: number, kind: TaskStep["kind"]) => {
    const step = spec.steps[at];
    if (step?.kind !== "parallel") return;
    setSpec({ ...spec, steps: spec.steps.map((s, i) => (i === at ? { ...step, steps: [...step.steps, task(kind)] } : s)) });
    setSelected({ step: at, branch: step.steps.length });
  };

  const save = async () => {
    if (yamlError) return toast("Fix the YAML first", "error");
    try {
      const saved = await api.saveWorkflow(id, spec);
      await qc.invalidateQueries({ queryKey: keys.workflows });
      toast(`Saved ${saved.name}`, "info");
      editWorkflow(saved.id);
    } catch (e) {
      toast(errorMessage(e), "error");
    }
  };

  const graph = (
    <WorkflowGraph steps={spec.steps} experts={experts} selected={selected} onSelect={setSelected} onAdd={add} onAddBranch={addBranch} />
  );
  const yamlBody = (
    <>
      <div className="flex items-center gap-2 border-b border-line px-3 py-1.5 font-mono text-[11px] text-faint">
        <span className="truncate">workflows/{id ?? "new"}.yaml</span>
        <span className={clsx("ml-auto flex items-center gap-1", yamlError ? "text-removed" : "text-added")}>
          {yamlError ? <X size={11} /> : <Check size={11} />}
          {yamlError ?? "valid"}
        </span>
      </div>
      <Textarea
        aria-label="Workflow YAML"
        spellCheck={false}
        className="min-h-0 flex-1 resize-none rounded-none border-0 font-mono text-[12px]"
        value={yaml}
        onChange={(e) => typeYaml(e.target.value)}
      />
    </>
  );

  return (
    <div className="main-view flex h-full flex-col">
      <ViewHeader icon={<WorkflowIcon size={15} className="text-muted" />} title="Workflows" />
      <div className="main-view-panes flex min-h-0 flex-1 text-[13px]">
        {list}
        <div className="flex min-w-0 flex-1 flex-col gap-[inherit]">
          <PaneBar className="pane">
        <Input
          aria-label="Workflow name"
          className="h-7 min-w-[160px] flex-1 max-w-[300px] font-semibold"
          placeholder="Name this workflow"
          value={spec.name}
          onChange={(e) => setSpec({ ...spec, name: e.target.value })}
        />
        <BarActions>
        <ChangeWithPrompt
          placeholder="Add a reviewer after the implementer; on failure go back to it, at most twice."
          onChange={async (request) => {
            setSpec(await draft.workflow(request, spec));
            toast("Check the change, then save it", "info");
          }}
        />
        <Segmented
          value={mode}
          onChange={setMode}
          choices={[
            { value: "visual", label: "Visual" },
            { value: "yaml", label: "YAML" },
            { value: "both", label: "Both" },
          ]}
        />
        <Button onClick={() => openPage("workflows")}>Cancel</Button>
        <Button variant="primary" onClick={save}>
          Save
        </Button>
            </BarActions>
          </PaneBar>
          <div className="main-view-panes flex min-h-0 flex-1">
        {mode !== "yaml" && (
          <div className="pane min-w-[200px] flex-1 overflow-auto">{graph}</div>
        )}
        {mode === "yaml" && <div className="pane flex min-h-0 min-w-0 flex-1 flex-col">{yamlBody}</div>}
        {mode === "both" && (
          <ResizablePane panel="workflowYaml" className="min-h-0 flex-col">
            {yamlBody}
          </ResizablePane>
        )}
        {mode !== "yaml" && (
          <ResizablePane panel="stepInspector">
            <div className="min-h-0 flex-1 overflow-y-auto p-4">
              <StepInspector spec={spec} selected={selected} experts={experts} onChange={setSpec} onSelect={setSelected} />
            </div>
          </ResizablePane>
        )}
          </div>
        </div>
      </div>
    </div>
  );
}
