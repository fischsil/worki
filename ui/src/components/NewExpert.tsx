import { useQueryClient } from "@tanstack/react-query";
import { type ReactNode, useState } from "react";

import { api, type Expert, type ExpertSpec } from "../lib/api";
import { keys, useAgentSettings } from "../lib/queries";
import { useAsyncAction } from "../lib/useAsyncAction";
import { ExpertRunsWith } from "./AgentChips";
import { Button, ErrorText, Field, Input, Textarea } from "./ui";

/** A new expert in the Experts screen's detail box, with Cancel and Save in the bar on top. */
export function NewExpert({
  onClose,
  onCreated,
  headerActions,
}: {
  onClose: () => void;
  onCreated: (e: Expert) => void;
  headerActions: (actions: ReactNode) => ReactNode;
}) {
  const qc = useQueryClient();
  const { data: agents } = useAgentSettings();
  const { busy, error, run } = useAsyncAction();
  const [spec, setSpec] = useState<ExpertSpec>({
    name: "",
    description: "",
    agent: agents?.defaultProfile ?? "claude",
    model: "",
    effort: "high",
    permission: "edit files",
    instructions: "",
  });
  const set = (change: Partial<ExpertSpec>) => setSpec((s) => ({ ...s, ...change }));
  const create = () =>
    run(async () => {
      const expert = await api.saveExpert(null, spec);
      await qc.invalidateQueries({ queryKey: keys.experts });
      onCreated(expert);
    });

  return (
    <section className="flex min-w-0 flex-col gap-3">
      <Field label="Name">
        <Input autoFocus value={spec.name} placeholder="Security reviewer" onChange={(e) => set({ name: e.target.value })} />
      </Field>
      <Field label="Description">
        <Input
          value={spec.description}
          placeholder="Checks the diff for secrets in argv and unsafe shell calls."
          onChange={(e) => set({ description: e.target.value })}
        />
      </Field>
      <ExpertRunsWith value={spec} onChange={set} />
      <Field label="Instructions">
        <Textarea rows={10} value={spec.instructions} placeholder="What the expert does, what it reads and what it produces." onChange={(e) => set({ instructions: e.target.value })} />
      </Field>
      {error && <ErrorText>{error}</ErrorText>}
      {headerActions(
        <>
          <Button onClick={onClose}>Cancel</Button>
          <Button variant="primary" disabled={busy} onClick={create}>
            Save
          </Button>
        </>,
      )}
    </section>
  );
}
