import { useQueryClient } from "@tanstack/react-query";
import clsx from "clsx";
import { MessageSquare, Pencil, Plus, SlidersHorizontal, SquareTerminal, Trash2 } from "lucide-react";
import { type ReactNode, useEffect, useRef, useState } from "react";

import {
  type AgentProfile,
  type AgentSettings,
  api,
  errorMessage,
  agentTitle,
  builtInAgents,
  skipPermissionsFlag,
  withSkipPermissions,
} from "../lib/api";
import { keys } from "../lib/queries";
import { useUi } from "../lib/store";
import { AgentIcon } from "./AgentIcon";
import { ClaudeSettingsDialog } from "./ClaudeSettingsDialog";
import { Button, Checkbox, DefaultMark, Dialog, ErrorText, Field, Group, IconButton, Input, NestedDialog } from "./ui";

/** Claude Code, Codex, Antigravity and Grok are always there; other agents are added below them. Saved as you change it. */
export function AgentSettingsDialog({ settings, onClose }: { settings: AgentSettings; onClose: () => void }) {
  const qc = useQueryClient();
  const { profiles, setProfiles, defaultId, setDefaultId, error, setError } = useSavedProfiles(settings);
  const [editingClaude, setEditingClaude] = useState(false);
  const [editing, setEditing] = useState<AgentProfile | null>(null);

  const claude = profiles.find((p) => p.id === "claude");
  const codex = profiles.find((p) => p.id === "codex");
  const antigravity = profiles.find((p) => p.id === "agy");
  const grok = profiles.find((p) => p.id === "grok");
  const others = profiles.filter((p) => !builtInAgents().some((a) => a.executable === p.id));

  const update = (agent: AgentProfile) =>
    setProfiles((ps) =>
      ps.some((p) => p.id === agent.id) ? ps.map((p) => (p.id === agent.id ? agent : p)) : [...ps, agent],
    );
  const setCommand = (agent: AgentProfile) => (command: string) => update({ ...agent, command });
  const defaultMark = (agent: AgentProfile) => (
    <DefaultMark isDefault={agent.id === defaultId} onMakeDefault={() => setDefaultId(agent.id)} />
  );

  async function setRemoteControl(on: boolean) {
    try {
      await api.setRemoteControl(on);
      setError(null);
      await qc.invalidateQueries({ queryKey: keys.agentSettings });
    } catch (e) {
      setError(errorMessage(e));
    }
  }

  return (
    <Dialog title="Agents" onClose={onClose} width={600}>
      <Group title="Starting agents">
        <OpenAs />
      </Group>

      <Group title="Built in">
        {claude && (
          <AgentBox agent={claude} isDefault={claude.id === defaultId} aside={defaultMark(claude)}>
            <CommandField agent={claude} placeholder="claude --model opus" onChange={setCommand(claude)} />
            <Yolo agent={claude} onChange={setCommand(claude)} />
            <Checkbox
              checked={settings.remoteControl}
              onChange={setRemoteControl}
              hint="Starts all Claude Code sessions with it, except those signing in with a token, which can't use it. For one chat only, turn it on below its message box."
            >
              <span className="text-[13px]">Remote Control for every session</span>
            </Checkbox>
            <div className="flex flex-col gap-1.5">
              <Button className="self-start" onClick={() => setEditingClaude(true)}>
                <SlidersHorizontal size={12} />
                Settings for isolated sessions…
              </Button>
              <span className="text-[13px] leading-relaxed text-faint">
                For User Isolation, Docker (sbx), Docker, Podman and Apple containers.
              </span>
            </div>
          </AgentBox>
        )}
        {codex && (
          <AgentBox agent={codex} isDefault={codex.id === defaultId} aside={defaultMark(codex)}>
            <CommandField agent={codex} placeholder="codex --model o3" onChange={setCommand(codex)} />
            <Yolo agent={codex} onChange={setCommand(codex)} />
          </AgentBox>
        )}
        {antigravity && (
          <AgentBox agent={antigravity} isDefault={antigravity.id === defaultId} aside={defaultMark(antigravity)}>
            <CommandField agent={antigravity} placeholder="agy --sandbox" onChange={setCommand(antigravity)} />
            <Yolo agent={antigravity} onChange={setCommand(antigravity)} />
            <span className="text-[13px] leading-relaxed text-faint">
              Google's agent CLI. On this Mac it signs in with your Google account (run <code>agy</code> once in a
              terminal); in containers with an Antigravity account or a GEMINI_API_KEY secret.
            </span>
          </AgentBox>
        )}
        {grok && (
          <AgentBox agent={grok} isDefault={grok.id === defaultId} aside={defaultMark(grok)}>
            <CommandField agent={grok} placeholder="grok --model grok-4.6" onChange={setCommand(grok)} />
            <Yolo agent={grok} onChange={setCommand(grok)} />
            <span className="text-[13px] leading-relaxed text-faint">
              xAI's agent CLI. On this Mac it uses your own login (run <code>grok login</code> once in a terminal); in
              containers a Grok account or an XAI_API_KEY secret.
            </span>
          </AgentBox>
        )}
      </Group>

      <Group title="Other agents">
        {others.length > 0 ? (
          <div className="flex flex-col divide-y divide-line rounded-lg border border-line">
            {others.map((p) => (
              <div key={p.id} className="flex items-center gap-3 px-3 py-2">
                <AgentIcon command={p.command} className="text-faint" />
                <div className="min-w-0 flex-1">
                  <div className="truncate text-[13px]">{p.name}</div>
                  <div className="truncate font-mono text-[11px] text-faint">{p.command}</div>
                </div>
                {defaultMark(p)}
                <IconButton label="Edit agent" onClick={() => setEditing(p)}>
                  <Pencil size={13} />
                </IconButton>
                <IconButton label="Remove agent" onClick={() => setProfiles((ps) => ps.filter((x) => x.id !== p.id))}>
                  <Trash2 size={13} />
                </IconButton>
              </div>
            ))}
          </div>
        ) : (
          <p className="-mt-1 text-[13px] leading-relaxed text-faint">
            Any command-line agent, such as Aider.
          </p>
        )}
        <Button
          className="self-start"
          onClick={() => setEditing({ id: crypto.randomUUID(), name: "", command: "", install: null })}
        >
          <Plus size={13} />
          Add agent
        </Button>
      </Group>

      <ErrorText>{error}</ErrorText>
      {editingClaude && (
        <ClaudeSettingsDialog settings={settings.claudeSettings} onClose={() => setEditingClaude(false)} />
      )}
      {editing && (
        <AgentDialog
          agent={editing}
          isNew={!profiles.some((p) => p.id === editing.id)}
          onSave={(agent) => {
            update(agent);
            setEditing(null);
          }}
          onClose={() => setEditing(null)}
        />
      )}
    </Dialog>
  );
}

/** The agents as edited here, saved shortly after each change. Incomplete ones aren't saved. */
function useSavedProfiles(settings: AgentSettings) {
  const qc = useQueryClient();
  const [profiles, setProfiles] = useState(settings.profiles);
  const [chosenDefault, setDefaultId] = useState(settings.defaultProfile);
  const [error, setError] = useState<string | null>(null);
  const defaultId = profiles.some((p) => p.id === chosenDefault) ? chosenDefault : (profiles[0]?.id ?? null);

  const saved = useRef(JSON.stringify({ profiles: settings.profiles, defaultProfile: settings.defaultProfile }));
  useEffect(() => {
    const complete = profiles
      .map((p) => ({ ...p, name: p.name.trim(), command: p.command.trim() }))
      .filter((p) => p.name && p.command);
    const snapshot = JSON.stringify({ profiles: complete, defaultProfile: defaultId });
    if (snapshot === saved.current) return;
    const timer = setTimeout(async () => {
      try {
        await api.saveAgentProfiles(complete, defaultId);
        saved.current = snapshot;
        setError(null);
        await qc.invalidateQueries({ queryKey: keys.agentSettings });
      } catch (e) {
        setError(errorMessage(e));
      }
    }, 400);
    return () => clearTimeout(timer);
  }, [profiles, defaultId, qc]);

  return { profiles, setProfiles, defaultId, setDefaultId, error, setError };
}

function OpenAs() {
  const agentView = useUi((s) => s.agentView);
  const setAgentView = useUi((s) => s.setAgentView);
  const options = [
    { id: "chat", label: "Chat", icon: <MessageSquare size={13} /> },
    { id: "terminal", label: "Terminal", icon: <SquareTerminal size={13} /> },
  ] as const;
  return (
    <Field
      label="Agents that can chat open as"
      hint="The + menu offers both."
    >
      <div className="flex w-fit rounded-md border border-line p-0.5">
        {options.map(({ id, label, icon }) => (
          <button
            key={id}
            onClick={() => setAgentView(id)}
            className={clsx(
              "flex h-7 items-center gap-1.5 rounded px-3 text-[13px]",
              agentView === id ? "bg-selected font-medium text-fg" : "text-muted hover:text-fg",
            )}
          >
            {icon}
            {label}
          </button>
        ))}
      </div>
    </Field>
  );
}

function AgentBox({
  agent,
  isDefault,
  aside,
  children,
}: {
  agent: AgentProfile;
  isDefault: boolean;
  aside: ReactNode;
  children: ReactNode;
}) {
  return (
    <div
      className={clsx(
        "flex flex-col gap-3 rounded-lg border bg-panel p-3",
        isDefault ? "border-accent/50" : "border-line",
      )}
    >
      <div className="flex items-center justify-between gap-2">
        <span className="flex items-center gap-2 text-[13px] font-semibold">
          <AgentIcon command={agent.command} />
          {agentTitle(agent.id)}
        </span>
        {aside}
      </div>
      {children}
    </div>
  );
}

function CommandField({
  agent,
  placeholder,
  onChange,
}: {
  agent: AgentProfile;
  placeholder: string;
  onChange: (command: string) => void;
}) {
  return (
    <Field label="Command">
      <Input
        value={agent.command}
        onChange={(e) => onChange(e.target.value)}
        placeholder={placeholder}
        className="font-mono text-xs"
      />
    </Field>
  );
}

function Yolo({ agent, onChange }: { agent: AgentProfile; onChange: (command: string) => void }) {
  const flag = skipPermissionsFlag(agent.command);
  if (!flag) return null;
  return (
    <Checkbox
      checked={agent.command.split(/\s+/).includes(flag)}
      onChange={(on) => onChange(withSkipPermissions(agent.command, on))}
      hint={
        <>
          Adds <span className="font-mono">{flag}</span>: no permission prompts. Best with isolation.
        </>
      }
    >
      <span className="text-[13px]">YOLO mode</span>
    </Checkbox>
  );
}

function AgentDialog({
  agent,
  isNew,
  onSave,
  onClose,
}: {
  agent: AgentProfile;
  isNew: boolean;
  onSave: (agent: AgentProfile) => void;
  onClose: () => void;
}) {
  const [name, setName] = useState(agent.name);
  const [command, setCommand] = useState(agent.command);
  const [install, setInstall] = useState(agent.install ?? "");
  const complete = name.trim() !== "" && command.trim() !== "";

  function save() {
    if (complete) onSave({ ...agent, name: name.trim(), command: command.trim(), install: install.trim() || null });
  }

  return (
    <NestedDialog
      title={isNew ? "Add agent" : `Edit ${agent.name}`}
      onClose={onClose}
      width={480}
      footer={
        <>
          <Button variant="ghost" onClick={onClose}>
            Cancel
          </Button>
          <Button variant="primary" onClick={save} disabled={!complete}>
            {isNew ? "Add" : "Save"}
          </Button>
        </>
      }
    >
      <form
        className="flex flex-col gap-4"
        onSubmit={(e) => {
          e.preventDefault();
          save();
        }}
      >
        <Field label="Name">
          <Input autoFocus value={name} onChange={(e) => setName(e.target.value)} placeholder="Aider" />
        </Field>
        <Field label="Command" hint="Runs in the worktree through your login shell.">
          <Input
            value={command}
            onChange={(e) => setCommand(e.target.value)}
            placeholder="aider --model sonnet"
            className="font-mono text-xs"
          />
        </Field>
        <Field
          label="Install command"
          hint="Optional. Installs the agent in isolated environments."
        >
          <Input
            value={install}
            onChange={(e) => setInstall(e.target.value)}
            placeholder="pip install aider-chat"
            className="font-mono text-xs"
          />
        </Field>
        <button type="submit" hidden />
      </form>
    </NestedDialog>
  );
}
