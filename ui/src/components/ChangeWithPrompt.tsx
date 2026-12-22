import { Sparkles } from "lucide-react";
import { useState } from "react";

import { api, type WorkflowSpec, type Writer } from "../lib/api";
import { askPrompt } from "../lib/askPrompts";
import { useProjects } from "../lib/queries";
import { useUi } from "../lib/store";
import { useAsyncAction } from "../lib/useAsyncAction";
import { useWriter } from "../lib/writer";
import { Dialog } from "./Dialog";
import { Button, ErrorText, Textarea } from "./ui";

/** Where the writer runs, as for commit messages: in the open worktree's isolation, else the
 * first project's checkout. */
function useWriterPlace(): string | null {
  const selected = useUi((s) => s.selectedWorktreePath);
  const { data: projects = [] } = useProjects();
  return selected ?? projects[0]?.repoPath ?? null;
}

function useDraft() {
  const worktreePath = useWriterPlace();
  const writer = useWriter();
  return <T,>(draft: (worktreePath: string, writer: Writer) => Promise<T>) => {
    if (!worktreePath) throw new Error("Add a project first");
    return draft(worktreePath, writer);
  };
}

/** Has the writer agent write an expert's SKILL.md: a new one when `current` is empty. */
export function useDraftExpert() {
  const draft = useDraft();
  return (request: string, current: string) =>
    draft((worktreePath, writer) => api.draftExpert(worktreePath, askPrompt("expert"), request, current, writer));
}

/** Has the writer agent write a workflow: a change of `current`, or a new one without it. */
export function useDraftWorkflow() {
  const draft = useDraft();
  return (request: string, current: WorkflowSpec | null) =>
    draft((worktreePath, writer) => api.draftWorkflow(worktreePath, askPrompt("workflow"), request, current, writer));
}

/** The same "Change with a prompt" action for experts and workflows: asks what to change, then
 * hands it to `onChange`, which has the writer agent do it. */
export function ChangeWithPrompt({
  label = "Change with a prompt",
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
          <p className="text-xs text-muted">The writing agent from the settings does it, as it writes commit messages.</p>
          {error && <ErrorText>{error}</ErrorText>}
        </Dialog>
      )}
    </>
  );
}
