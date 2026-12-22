import { useQuery, useQueryClient } from "@tanstack/react-query";
import clsx from "clsx";
import { Plus, Trash2, UserRound } from "lucide-react";
import { useEffect, useState } from "react";

import { api, errorMessage, type Expert, type ExpertPermission, type ExpertSpec } from "../lib/api";
import { keys, useAgentNameOf, useExperts } from "../lib/queries";
import { plural } from "../lib/text";
import { toast } from "../lib/toast";
import { AgentChips, Pick } from "./AgentChips";
import { askPrompt } from "../lib/askPrompts";
import { ChangeWithPrompt, useWriter } from "./ChangeWithPrompt";
import { ExpertDialog } from "./ExpertDialog";
import { Button, Input, Textarea } from "./ui";

export const PERMISSIONS: { value: ExpertPermission; label: string }[] = [
  { value: "edit files", label: "can edit files" },
  { value: "read only", label: "can only read" },
];

export function useExpertLine() {
  const agentName = useAgentNameOf();
  return (e: Pick<Expert, "agent" | "model" | "effort" | "permission">) =>
    `${agentName(e.agent)} · ${e.model} · ${e.effort} · ${e.permission}`;
}

function useSaveExpert() {
  const qc = useQueryClient();
  return async (id: string | null, save: () => Promise<Expert>) => {
    try {
      const expert = await save();
      await qc.invalidateQueries({ queryKey: keys.experts });
      if (id) await qc.invalidateQueries({ queryKey: keys.expertText(id) });
      return expert;
    } catch (e) {
      toast(errorMessage(e), "error");
      return null;
    }
  };
}

export function ExpertsView() {
  const { data: experts = [], isFetched } = useExperts();
  const [selected, setSelected] = useState<string | null>(null);
  const [creating, setCreating] = useState(false);
  const line = useExpertLine();
  const qc = useQueryClient();
  const draft = useDraftExpert();
  const expert = experts.find((e) => e.id === selected) ?? experts[0];

  return (
    <div className="main-view flex h-full flex-col">
      <header data-tauri-drag-region className="main-view-header flex h-13 shrink-0 items-center gap-3 border-b border-line bg-bar px-5">
        <UserRound size={15} className="text-muted" />
        <h1 className="text-[14px] font-semibold">Experts</h1>
        <span className="text-xs text-muted">{plural(experts.length, "expert")} · for every project</span>
        <span className="ml-auto" />
        <ChangeWithPrompt
          label="Write with a prompt"
          placeholder="An expert that reviews a change for security problems and only reports them."
          onChange={async (request, worktreePath) => {
            const text = await draft(request, "", worktreePath);
            const created = await api.saveExpertText(null, text);
            await qc.invalidateQueries({ queryKey: keys.experts });
            setSelected(created.id);
          }}
        />
        <Button variant="primary" onClick={() => setCreating(true)}>
          <Plus size={13} /> New expert
        </Button>
      </header>
      <div className="pane flex min-h-0 flex-1 flex-col gap-3 overflow-y-auto px-5 py-4 text-[13px]">
        <p className="max-w-[720px] text-xs text-muted">
          An expert is one skill with its own agent, model and permissions. A workflow step runs it in a new session.
        </p>
        {isFetched && experts.length === 0 ? (
          <p className="py-10 text-center text-muted">No experts yet. Create one, then use it in a workflow.</p>
        ) : (
          <div className="grid min-h-0 grid-cols-[minmax(200px,280px)_minmax(0,1fr)] items-start gap-4">
            <div role="list" className="flex flex-col gap-0.5 rounded-lg border border-line p-1.5">
              {experts.map((e) => (
                <button
                  key={e.id}
                  role="listitem"
                  aria-current={e.id === expert?.id}
                  onClick={() => setSelected(e.id)}
                  className={clsx("flex flex-col rounded-md px-2.5 py-1.5 text-left", e.id === expert?.id ? "bg-selected" : "hover:bg-hover")}
                >
                  <span className="font-semibold">{e.name}</span>
                  <span className="truncate text-[11px] text-muted">{line(e)}</span>
                </button>
              ))}
            </div>
            {expert && <ExpertDetail key={expert.id} expert={expert} onDeleted={() => setSelected(null)} />}
          </div>
        )}
      </div>
      {creating && <ExpertDialog onClose={() => setCreating(false)} onCreated={(e) => setSelected(e.id)} />}
    </div>
  );
}

/** Has the writer agent write an expert's SKILL.md: a new one when `current` is empty. */
function useDraftExpert() {
  const { writer, agentList } = useWriter();
  return (request: string, current: string, worktreePath: string) =>
    api.draftExpert(worktreePath, askPrompt("expert", { request, current: current || "(empty)", agents: agentList }), writer);
}

function ExpertDetail({ expert, onDeleted }: { expert: Expert; onDeleted: () => void }) {
  const qc = useQueryClient();
  const draftExpert = useDraftExpert();
  const saveExpert = useSaveExpert();
  const [name, setName] = useState(expert.name);
  const [description, setDescription] = useState(expert.description);
  const { data: text } = useQuery({ queryKey: keys.expertText(expert.id), queryFn: () => api.expertText(expert.id) });
  const [draft, setDraft] = useState<string | null>(null);
  useEffect(() => setDraft(null), [text]);

  const spec: ExpertSpec = {
    name: expert.name,
    description: expert.description,
    agent: expert.agent,
    model: expert.model,
    effort: expert.effort,
    permission: expert.permission,
    instructions: expert.instructions,
  };
  const save = (change: Partial<ExpertSpec>) => saveExpert(expert.id, () => api.saveExpert(expert.id, { ...spec, ...change }));
  const saveText = async () => {
    if (draft !== null && (await saveExpert(expert.id, () => api.saveExpertText(expert.id, draft)))) toast(`Saved ${expert.name}`);
  };
  const remove = async () => {
    try {
      await api.deleteExpert(expert.id);
      await qc.invalidateQueries({ queryKey: keys.experts });
      onDeleted();
    } catch (e) {
      toast(errorMessage(e), "error");
    }
  };

  return (
    <section className="flex min-w-0 flex-col gap-3 rounded-lg border border-line p-4">
      <div className="flex flex-wrap items-center gap-3">
        <Input
          className="h-8 max-w-[280px] text-[15px] font-semibold"
          aria-label="Expert name"
          value={name}
          onChange={(e) => setName(e.target.value)}
          onBlur={() => name.trim() && name !== expert.name && save({ name: name.trim() })}
        />
        <span className="font-mono text-[11px] text-faint">experts/{expert.id}/SKILL.md</span>
      </div>
      <Input
        aria-label="Description"
        value={description}
        onChange={(e) => setDescription(e.target.value)}
        onBlur={() => description.trim() && description !== expert.description && save({ description: description.trim() })}
      />
      <div className="leading-9">
        It runs with <AgentChips value={spec} onChange={(v) => save(v)} />, and it{" "}
        <Pick value={expert.permission} onChange={(e) => save({ permission: e.target.value as ExpertPermission })} aria-label="Permission">
          {PERMISSIONS.map((p) => (
            <option key={p.value} value={p.value}>
              {p.label}
            </option>
          ))}
        </Pick>
        .
      </div>
      <div className="flex items-center gap-2">
        <span className="text-[12px] font-medium">SKILL.md</span>
        <span className="ml-auto" />
        <ChangeWithPrompt
          placeholder="Also check that the tests cover the change."
          onChange={async (request, worktreePath) => {
            const changed = await draftExpert(request, draft ?? text ?? "", worktreePath);
            if (await saveExpert(expert.id, () => api.saveExpertText(expert.id, changed))) toast(`Changed ${expert.name}`, "info");
          }}
        />
        <Button variant="ghost" className="text-removed" onClick={remove}>
          <Trash2 size={13} /> Delete
        </Button>
      </div>
      <Textarea
        className="min-h-[320px] font-mono text-[12px]"
        spellCheck={false}
        aria-label="SKILL.md"
        value={draft ?? text ?? ""}
        onChange={(e) => setDraft(e.target.value)}
      />
      <div className="flex items-center gap-3">
        <span className="text-xs text-muted">Changes apply to every workflow that uses {expert.name}.</span>
        <Button variant="primary" className="ml-auto" disabled={draft === null} onClick={saveText}>
          Save
        </Button>
      </div>
    </section>
  );
}
