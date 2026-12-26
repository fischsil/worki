import { useQuery, useQueryClient } from "@tanstack/react-query";
import clsx from "clsx";
import { Copy, MoreHorizontal, Trash2, UserRound } from "lucide-react";
import { type ReactNode, useEffect, useState } from "react";

import { api, errorMessage, type Expert, type ExpertSpec } from "../lib/api";
import { keys, useAgentNameOf, useExperts } from "../lib/queries";
import { plural } from "../lib/text";
import { toast } from "../lib/toast";
import { useAct } from "../lib/useAct";
import { ExpertRunsWith } from "./AgentChips";
import { ChangeWithPrompt, useDraft } from "./ChangeWithPrompt";
import { NewExpert } from "./NewExpert";
import { LibraryList, NewRow, useHeaderActions, ViewHeader } from "./ViewHeader";
import { Menu } from "./Menu";
import { Button, IconButton, Input, Textarea } from "./ui";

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
  const draft = useDraft();
  const expert = creating ? undefined : (experts.find((e) => e.id === selected) ?? experts[0]);
  const open = (id: string) => {
    setCreating(false);
    setSelected(id);
  };
  const header = useHeaderActions();
  const act = useAct(keys.experts);
  const duplicate = ({ id: _id, source: _source, hash: _hash, ...spec }: Expert) =>
    act(async () => setSelected((await api.saveExpert(null, { ...spec, name: `${spec.name} copy` })).id));
  const remove = (id: string) => act(() => api.deleteExpert(id));

  return (
    <div className="main-view flex h-full flex-col">
      <ViewHeader icon={<UserRound size={15} className="text-muted" />} title="Experts" count={plural(experts.length, "expert")}>
        {header.slot}
      </ViewHeader>
      <div className="main-view-panes flex min-h-0 flex-1 text-[13px]">
        <LibraryList
          noun="expert"
          writePlaceholder="An expert that reviews a change for security problems and only reports them."
          onWrite={async (request) => {
            const created = await api.saveExpertText(null, await draft.expert(request, ""));
            await qc.invalidateQueries({ queryKey: keys.experts });
            open(created.id);
          }}
          onNew={() => setCreating(true)}
        >
          {creating && <NewRow noun="expert" />}
          {experts.map((e) => (
            <div
              key={e.id}
              role="listitem"
              aria-current={e.id === expert?.id}
              className={clsx("group flex items-center gap-2 rounded-md px-2.5 py-1.5", e.id === expert?.id ? "bg-selected" : "hover:bg-hover")}
            >
              <button onClick={() => open(e.id)} className="flex min-w-0 flex-1 flex-col text-left">
                <span className="truncate font-semibold">{e.name}</span>
                <span className="truncate text-[11px] text-muted">{line(e)}</span>
              </button>
              <Menu
                trigger={(t) => (
                  <IconButton label="Expert actions" onClick={t} className="opacity-0 group-hover:opacity-100 focus-visible:opacity-100">
                    <MoreHorizontal size={14} />
                  </IconButton>
                )}
                items={[
                  { label: "Duplicate", icon: <Copy size={13} />, onSelect: () => duplicate(e) },
                  { label: "Delete", icon: <Trash2 size={13} />, danger: true, onSelect: () => remove(e.id) },
                ]}
              />
            </div>
          ))}
          {isFetched && experts.length === 0 && <p className="px-2.5 py-3 text-xs text-muted">No experts yet.</p>}
        </LibraryList>
        <div className="pane flex min-w-0 flex-1 flex-col gap-3 overflow-y-auto px-5 py-4">
          <p className="max-w-[720px] text-xs text-muted">
            An expert is one skill with its own agent, model and permissions. A workflow step runs it in a new session, and any agent can
            call it with <code>/expert</code>.
          </p>
          {creating ? (
            <NewExpert onClose={() => setCreating(false)} onCreated={(e) => open(e.id)} headerActions={header.portal} />
          ) : expert ? (
            <ExpertDetail key={expert.id} expert={expert} headerActions={header.portal} />
          ) : (
            isFetched && <p className="py-10 text-center text-muted">Create an expert, then use it in a workflow.</p>
          )}
        </div>
      </div>
    </div>
  );
}

function ExpertDetail({ expert, headerActions }: { expert: Expert; headerActions: (actions: ReactNode) => ReactNode }) {
  const { id, source: _source, hash: _hash, ...spec } = expert;
  const drafts = useDraft();
  const saveExpert = useSaveExpert();
  const [name, setName] = useState(expert.name);
  const [description, setDescription] = useState(expert.description);
  const { data: text } = useQuery({ queryKey: keys.expertText(id), queryFn: () => api.expertText(id) });
  const [draft, setDraft] = useState<string | null>(null);
  useEffect(() => setDraft(null), [text]);
  const [runsWith, setRunsWith] = useState<Partial<ExpertSpec>>({});
  useEffect(() => setRunsWith({}), [expert.hash]);

  const save = (change: Partial<ExpertSpec>) => saveExpert(id, () => api.saveExpert(id, { ...spec, ...change }));
  const changeRunsWith = (change: Partial<ExpertSpec>) => {
    const next = { ...runsWith, ...change };
    setRunsWith(next);
    const { model, effort } = { ...spec, ...next };
    if (model && effort) save(next);
  };
  const saveText = async () => {
    if (draft !== null && (await saveExpert(id, () => api.saveExpertText(id, draft)))) toast(`Saved ${expert.name}`, "info");
  };

  return (
    <section className="flex min-w-0 flex-col gap-3">
      <div className="flex flex-wrap items-center gap-3">
        <Input
          className="h-8 max-w-[280px] text-[15px] font-semibold"
          aria-label="Expert name"
          value={name}
          onChange={(e) => setName(e.target.value)}
          onBlur={() => name.trim() && name !== expert.name && save({ name: name.trim() })}
        />
        <span className="font-mono text-[11px] text-faint">experts/{id}/SKILL.md</span>
      </div>
      <Input
        aria-label="Description"
        value={description}
        onChange={(e) => setDescription(e.target.value)}
        onBlur={() => description.trim() && description !== expert.description && save({ description: description.trim() })}
      />
      <ExpertRunsWith value={{ ...spec, ...runsWith }} onChange={changeRunsWith} />
      <span className="text-[12px] font-medium">SKILL.md</span>
      <Textarea
        className="min-h-[320px] font-mono text-[12px]"
        spellCheck={false}
        aria-label="SKILL.md"
        value={draft ?? text ?? ""}
        onChange={(e) => setDraft(e.target.value)}
      />
      <span className="text-xs text-muted">Changes apply to every workflow that uses {expert.name}.</span>
      {headerActions(
        <>
          <ChangeWithPrompt
            placeholder="Also check that the tests cover the change."
            onChange={async (request) => {
              const changed = await drafts.expert(request, draft ?? text ?? "");
              if (await saveExpert(id, () => api.saveExpertText(id, changed))) toast(`Changed ${expert.name}`, "info");
            }}
          />
          <Button variant="primary" disabled={draft === null} onClick={saveText}>
            Save
          </Button>
        </>,
      )}
    </section>
  );
}
