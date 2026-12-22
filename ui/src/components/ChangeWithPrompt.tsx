import { Sparkles } from "lucide-react";
import { useState } from "react";

import { api, DEFAULT_WRITER_COMMAND, errorMessage, type WorkflowSpec, type Writer } from "../lib/api";
import { askPrompt } from "../lib/askPrompts";
import { useAgentSettings, useExperts, useProjects } from "../lib/queries";
import { useUi } from "../lib/store";
import { Dialog } from "./Dialog";
import { Button, ErrorText, Textarea } from "./ui";

/** Where the writer agent runs and how, as for commit messages: in the open worktree's isolation,
 * else the first project's checkout. */
export function useWriter() {
  const writerCommand = useUi((s) => s.writerCommand);
  const selected = useUi((s) => s.selectedWorktreePath);
  const { data: projects = [] } = useProjects();
  const { data: agents } = useAgentSettings();
  const writer: Writer = { command: writerCommand.trim() || DEFAULT_WRITER_COMMAND, fork: null };
  const agentList = (agents?.profiles ?? []).map((p) => `- ${p.id}: ${p.name}`).join("\n");
  return { worktreePath: selected ?? projects[0]?.repoPath ?? null, writer, agentList };
}

/** Has the writer agent write a workflow: a change of `current`, or a new one without it. */
export function useDraftWorkflow() {
  const { writer, agentList } = useWriter();
  const { data: experts = [] } = useExperts();
  return async (request: string, current: WorkflowSpec | null, worktreePath: string) => {
    const prompt = askPrompt("workflow", {
      request,
      current: current ? await api.workflowYaml(current) : "(empty: write a new workflow)",
      experts: experts.map((e) => `- ${e.id}: ${e.name} (${e.description})`).join("\n"),
      agents: agentList,
    });
    return api.draftWorkflow(worktreePath, prompt, writer);
  };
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
  onChange: (request: string, worktreePath: string) => Promise<void>;
}) {
  const { worktreePath } = useWriter();
  const [open, setOpen] = useState(false);
  const [request, setRequest] = useState("");
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState<string | null>(null);
  const submit = async () => {
    if (!worktreePath) return;
    setBusy(true);
    setError(null);
    try {
      await onChange(request.trim(), worktreePath);
      setOpen(false);
      setRequest("");
    } catch (e) {
      setError(errorMessage(e));
    } finally {
      setBusy(false);
    }
  };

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
