import { Sparkles } from "lucide-react";
import { useState } from "react";

import { api, type WorkflowSpec } from "../lib/api";
import { askPrompt } from "../lib/askPrompts";
import { useModelList, useProjects } from "../lib/queries";
import { useUi } from "../lib/store";
import { useAsyncAction } from "../lib/useAsyncAction";
import { useDefinitionWriter } from "../lib/writer";
import { Dialog } from "./Dialog";
import { Button, ErrorText, Textarea } from "./ui";

/** Where the writer runs, as for commit messages: in the open worktree's isolation, else the
 * first project's checkout. */
function useWriterPlace(): string | null {
  const selected = useUi((s) => s.selectedWorktreePath);
  const { data: projects = [] } = useProjects();
  return selected ?? projects[0]?.repoPath ?? null;
}

/** Has the writer agent write an expert's SKILL.md or a workflow: a new one when `current` is empty. */
export function useDraft() {
  const worktreePath = useWriterPlace();
  const writer = useDefinitionWriter();
  const modelList = useModelList();
  const place = () => {
    if (!worktreePath) throw new Error("Add a project first");
    return worktreePath;
  };
  const prompt = async (kind: "expert" | "workflow") => {
    const text = askPrompt(kind);
    return text.includes("{models}") ? askPrompt(kind, { models: await modelList() }) : text;
  };
  return {
    expert: async (request: string, current: string) =>
      api.draftExpert(place(), await prompt("expert"), request, current, writer),
    workflow: async (request: string, current: WorkflowSpec | null) =>
      api.draftWorkflow(place(), await prompt("workflow"), request, current, writer),
  };
}

/** The same "Change with an agent" action for experts and workflows: asks what to change, then
 * hands it to `onChange`, which has the writer agent do it. */
export function ChangeWithPrompt({
  label = "Change with an agent",
  placeholder,
  onChange,
}: {
  label?: string;
  placeholder: string;
  onChange: (request: string) => Promise<void>;
}) {
  const worktreePath = useWriterPlace();
  const [open, setOpen] = useState(false);
  const [request, setRequest] = useState("");
  const { busy, error, run } = useAsyncAction();
  const submit = () =>
    run(async () => {
      await onChange(request.trim());
      setOpen(false);
      setRequest("");
    });

  return (
    <>
      <Button className="shrink-0 whitespace-nowrap" onClick={() => setOpen(true)} disabled={!worktreePath} title={worktreePath ? undefined : "Add a project first"}>
        <Sparkles size={13} /> {label}
      </Button>
      {open && (
        <Dialog
          title={label}
          onClose={() => !busy && setOpen(false)}
          footer={
            <>
              <Button onClick={() => setOpen(false)} disabled={busy}>
                Cancel
              </Button>
              <Button variant="primary" onClick={submit} disabled={busy || !request.trim()}>
                {busy ? "Writing…" : "Write it"}
              </Button>
            </>
          }
        >
          <Textarea autoFocus rows={4} value={request} placeholder={placeholder} onChange={(e) => setRequest(e.target.value)} />
          <p className="text-xs text-muted">The agent for experts and workflows does it; choose its model in the settings under Writing with an agent.</p>
          {error && <ErrorText>{error}</ErrorText>}
        </Dialog>
      )}
    </>
  );
}
