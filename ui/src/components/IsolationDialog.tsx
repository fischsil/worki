import { useQueryClient } from "@tanstack/react-query";
import { ask } from "@tauri-apps/plugin-dialog";
import { LoaderCircle, Trash2 } from "lucide-react";
import { useEffect, useState } from "react";

import { accountsOf, api, errorMessage, type Isolation, type LocalIsolation, isContainer } from "../lib/api";
import { AGENT_HOMES, hostIsMac } from "../lib/platform";
import { keys, useAgentSettings, useDoctor, useIsolationSettings, useUpdateIsolationSettings } from "../lib/queries";
import { AgentsPanel } from "./AgentsPanel";
import { DoctorPanel } from "./DoctorPanel";
import { IsolationPicker } from "./IsolationPicker";
import { ResourceFields } from "./ResourceFields";
import { Button, Dialog, ErrorText, Group } from "./ui";

const REMOVING = hostIsMac ? "Waiting for Terminal…" : "Removing…";
const REMOVAL_NOTE = hostIsMac
  ? "macOS only allows deleting accounts from Terminal, so worki opens a Terminal window: enter your password there. worki finishes once the account is gone."
  : "The system asks for an administrator password.";

export function IsolationDialog({ current, onClose }: { current: Isolation; onClose: () => void }) {
  const qc = useQueryClient();
  const [isolation, setIsolation] = useState<LocalIsolation>(current.kind === "ssh" ? { kind: "none" } : current);
  const [error, setError] = useState<string | null>(null);
  const valid = isolation.kind !== "macUser" || /^[A-Za-z0-9_][A-Za-z0-9_.-]{0,30}$/.test(isolation.user);
  const { data: checks } = useDoctor(valid ? isolation : null, null);
  const ready = isolation.kind === "none" || (!!checks?.length && !checks.some((c) => c.fix === "provision"));
  const userExists = isolation.kind === "macUser" && !!checks?.find((c) => c.id === "user")?.ok;
  const [removing, setRemoving] = useState(false);
  const { data: settings } = useIsolationSettings();
  const { mutate: updateSettings, error: updateError } = useUpdateIsolationSettings();
  const { data: agentSettings } = useAgentSettings();


  async function removeUser() {
    if (isolation.kind !== "macUser") return;
    const ok = await ask(
      `Remove the agent user “${isolation.user}”?\n\nThis stops its sessions, removes all file permissions worki gave it, and deletes the account and its home folder (${AGENT_HOMES}/${isolation.user}), including agents installed there and copied config. Your worktrees are not touched.\n\n${REMOVAL_NOTE}`,
      { title: "Remove agent user", kind: "warning", okLabel: "Remove user" },
    );
    if (!ok) return;
    setRemoving(true);
    setError(null);
    try {
      await api.removeIsolation(isolation);
      await Promise.all([
        qc.invalidateQueries({ queryKey: keys.isolationSettings }),
        qc.invalidateQueries({ queryKey: keys.projects }),
        qc.invalidateQueries({ queryKey: keys.sessions }),
        qc.invalidateQueries({ queryKey: keys.allDoctor }),
      ]);
      setIsolation({ kind: "none" });
    } catch (e) {
      setError(errorMessage(e));
    } finally {
      setRemoving(false);
    }
  }

  const pending = JSON.stringify(isolation) !== JSON.stringify(current);
  useEffect(() => {
    if (!pending || !valid || !ready || removing) return;
    const timer = setTimeout(() => updateSettings({ default: isolation }), 400);
    return () => clearTimeout(timer);
  }, [isolation, pending, valid, ready, removing, updateSettings]);

  return (
    <Dialog
      title="Default isolation"
      info="Where agents run unless a project or worktree picks another. Setup scripts run in the same place as the agents."
      onClose={onClose}
      width={560}
      footer={
        userExists && (
          <Button variant="ghost" className="mr-auto text-removed" onClick={removeUser} disabled={removing}>
            {removing ? <LoaderCircle size={13} className="animate-spin" /> : <Trash2 size={13} />}
            {removing ? REMOVING : "Remove user…"}
          </Button>
        )
      }
    >
      <IsolationPicker label="Where agents run" value={isolation} onChange={setIsolation} />
      {valid ? (
        <>
          <DoctorPanel isolation={isolation} projectId={null} />
          {ready && isolation.kind === "macUser" && <AgentsPanel isolation={isolation} />}
          {ready && isContainer(isolation) && !accountsOf(agentSettings, "claude").length && (
            <p className="text-[13px] leading-relaxed text-faint">
              Agents are installed in a worktree's container or sandbox the first time they start there. Claude Code signs in
              with an account: add one under Settings › Agents.
            </p>
          )}
        </>
      ) : (
        <ErrorText>Use letters, digits, “_”, “.” or “-” (max 31 characters).</ErrorText>
      )}
      {!ready && valid && <p className="text-[13px] text-faint">Finish the setup above; the default changes once it's done.</p>}
      {settings && (
        <Group title="Container resources">
          <ResourceFields value={settings.resources ?? {}} onChange={(resources) => updateSettings({ resources })} />
        </Group>
      )}
      <ErrorText>{error ?? (updateError && errorMessage(updateError))}</ErrorText>
    </Dialog>
  );
}
