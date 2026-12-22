import type { ComponentProps } from "react";

import { canChat, type ExpertPermission, type ExpertSpec } from "../lib/api";
import { useNarrow } from "../lib/narrow";
import { useAgentSettings } from "../lib/queries";
import { useUi } from "../lib/store";
import { chip, ChipInput } from "./ChipInput";
import { Select } from "./ui";

const EFFORTS = ["low", "medium", "high"];
const PERMISSIONS: Record<ExpertPermission, string> = { "edit files": "can edit files", "read only": "can only read" };

export function Pick(props: ComponentProps<"select">) {
  return useNarrow() ? <Select {...props} className="h-8 w-full" /> : <select {...props} className={chip} />;
}

export interface AgentChoice {
  agent: string;
  model: string;
  effort: string;
}

/** An agent profile, a model and an effort, each chosen: experts and prompt steps need all three. */
export function AgentChips({ value, onChange }: { value: AgentChoice; onChange: (v: AgentChoice) => void }) {
  const { data: agents } = useAgentSettings();
  const options = useUi((s) => s.agentOptions[value.agent]);
  const models = options?.models.filter((m) => m.value !== "default") ?? [];
  const known = models.find((m) => m.value === value.model)?.effortLevels ?? [...new Set(models.flatMap((m) => m.effortLevels))];
  const efforts = known.length ? known : EFFORTS;
  return (
    <>
      <Pick value={value.agent} onChange={(e) => onChange({ ...value, agent: e.target.value })} aria-label="Agent">
        {(agents?.profiles ?? []).map((p) => (
          <option key={p.id} value={p.id} disabled={!canChat(p)}>
            {p.name}
            {canChat(p) ? "" : " (can't chat)"}
          </option>
        ))}
      </Pick>{" "}
      <ChipInput value={value.model} onChange={(model) => onChange({ ...value, model })} placeholder="model" label="Model" options={models} />{" "}
      <ChipInput
        value={value.effort}
        onChange={(effort) => onChange({ ...value, effort })}
        placeholder="effort"
        label="Effort"
        options={efforts.map((v) => ({ value: v }))}
      />
    </>
  );
}

/** How an expert runs, as one sentence. */
export function ExpertRunsWith({ value, onChange }: { value: ExpertSpec; onChange: (change: Partial<ExpertSpec>) => void }) {
  return (
    <div className="leading-9">
      It runs with <AgentChips value={value} onChange={onChange} />, and it{" "}
      <Pick value={value.permission} onChange={(e) => onChange({ permission: e.target.value as ExpertPermission })} aria-label="Permission">
        {Object.entries(PERMISSIONS).map(([v, label]) => (
          <option key={v} value={v}>
            {label}
          </option>
        ))}
      </Pick>
      .
    </div>
  );
}
