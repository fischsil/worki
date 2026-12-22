import { useQueryClient } from "@tanstack/react-query";
import { useState } from "react";

import { api, type Expert, type ExpertSpec } from "../lib/api";
import { keys, useAgentSettings } from "../lib/queries";
import { useAsyncAction } from "../lib/useAsyncAction";
import { ExpertRunsWith } from "./AgentChips";
import { Dialog } from "./Dialog";
import { Button, ErrorText, Field, Input, Textarea } from "./ui";

export function ExpertDialog({ onClose, onCreated }: { onClose: () => void; onCreated: (e: Expert) => void }) {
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
      onClose();
    });

  return (
    <Dialog
      title="New expert"
      onClose={onClose}
      width={560}
      footer={
        <>
          <Button onClick={onClose}>Cancel</Button>
          <Button variant="primary" disabled={busy} onClick={create}>
            Create expert
          </Button>
        </>
      }
    >
      <div className="flex flex-col gap-3 text-[13px]">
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
          <Textarea rows={8} value={spec.instructions} placeholder="What the expert does, what it reads and what it produces." onChange={(e) => set({ instructions: e.target.value })} />
        </Field>
        {error && <ErrorText>{error}</ErrorText>}
      </div>
    </Dialog>
  );
}
