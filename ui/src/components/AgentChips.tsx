import type { ComponentProps } from "react";

import { canChat } from "../lib/api";
import { useNarrow } from "../lib/narrow";
import { useAgentOptions, useAgentSettings } from "../lib/queries";
import { chip, ChipInput } from "./ChipInput";
import { Select } from "./ui";

const EFFORTS = ["low", "medium", "high"];

function Pick(props: ComponentProps<"select">) {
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
  const { models, efforts: known, loading } = useAgentOptions(value.agent, value.model);
  const efforts = known.length ? known : EFFORTS;
  return (
    <>
      <Pick value={value.agent} onChange={(e) => onChange({ ...value, agent: e.target.value, model: "" })} aria-label="Agent">
        {(agents?.profiles ?? []).map((p) => (
          <option key={p.id} value={p.id} disabled={!canChat(p)}>
            {p.name}
            {canChat(p) ? "" : " (can't chat)"}
          </option>
        ))}
      </Pick>{" "}
      <ChipInput value={value.model} onChange={(model) => onChange({ ...value, model })} placeholder={loading ? "loading models…" : "model"} label="Model" options={models} />{" "}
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
export function ExpertRunsWith(props: ComponentProps<typeof AgentChips>) {
  return (
    <div className="leading-9">
      It runs with <AgentChips {...props} />.
    </div>
  );
}
