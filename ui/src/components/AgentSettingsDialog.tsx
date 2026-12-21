import { useQueryClient } from "@tanstack/react-query";
import {
  ChevronLeft,
  ChevronRight,
  MessageSquare,
  Plus,
  SlidersHorizontal,
  SquareTerminal,
  Trash2,
} from "lucide-react";
import { type ReactNode, useEffect, useRef, useState } from "react";

import {
  accountsOf,
  type AgentProfile,
  type AgentSettings,
  api,
  errorMessage,
  agentTitle,
  builtInAgents,
  skipPermissionsFlag,
  withSkipPermissions,
  isYolo,
  REMOTE_CONTROL_SETTING,
  type RemoteControlAgent,
} from "../lib/api";
import { useBackCloses } from "../lib/back";
import { useNarrow } from "../lib/narrow";
import { keys } from "../lib/queries";
import { useUi } from "../lib/store";
import { plural } from "../lib/text";
import { AccountList } from "./Accounts";
import { AgentIcon } from "./AgentIcon";
import { ClaudeSettingsDialog } from "./ClaudeSettingsDialog";
import {
  Button,
  Checkbox,
  DefaultMark,
  ErrorText,
  Field,
  Group,
  IconButton,
  InfoTip,
  Input,
  ListCard,
  YoloBadge,
} from "./ui";
import { Dialog, NestedDialog } from "./Dialog";
import { Segmented } from "./Segmented";
import { WritingSettings } from "./WritingSettings";
import { platform } from "../lib/platform";

/** Claude Code, Codex, Antigravity, Grok and OpenCode are always there; other agents are added below them. Saved as you change it. */
export function AgentSettingsDialog({
  settings,
  onClose,
}: {
  settings: AgentSettings;
  onClose: () => void;
}) {
  const qc = useQueryClient();
  const { profiles, setProfiles, defaultId, setDefaultId, error, setError } =
    useSavedProfiles(settings);
  const [editingClaude, setEditingClaude] = useState(false);
  const [editing, setEditing] = useState<AgentProfile | null>(null);

  const narrow = useNarrow();
  const [selected, setSelected] = useState<string | null>(null);
  useBackCloses(selected !== null, () => setSelected(null));
  const builtIns = builtInAgents().flatMap(({ executable }) =>
    profiles.filter((p) => p.id === executable),
  );
  const others = profiles.filter((p) => !builtIns.includes(p));

  const update = (agent: AgentProfile) =>
    setProfiles((ps) =>
      ps.some((p) => p.id === agent.id)
        ? ps.map((p) => (p.id === agent.id ? agent : p))
        : [...ps, agent],
    );
  const setCommand = (agent: AgentProfile) => (command: string) =>
    update({ ...agent, command });
  const defaultMark = (agent: AgentProfile) => (
    <DefaultMark
      isDefault={agent.id === defaultId}
      onMakeDefault={() => setDefaultId(agent.id)}
    />
  );

  async function setRemoteControl(agent: RemoteControlAgent, on: boolean) {
    try {
      await api.setRemoteControl(agent, on);
      setError(null);
      await qc.invalidateQueries({ queryKey: keys.agentSettings });
    } catch (e) {
      setError(errorMessage(e));
    }
  }

  const notes: Record<string, ReactNode> = {
    agy: (
      <>
        Google's agent CLI. On this {platform.host} it signs in with your Google
        account (run <code>agy</code> once in a terminal); in containers with an
        Antigravity account or a GEMINI_API_KEY secret.
      </>
    ),
    grok: (
      <>
        xAI's agent CLI. On this {platform.host} it uses your own login (run{" "}
        <code>grok login</code> once in a terminal); in containers a Grok
        account or an XAI_API_KEY secret.
      </>
    ),
    opencode: (
      <>
        The open-source agent CLI for any model provider. On this{" "}
        {platform.host} it uses your own providers (run{" "}
        <code>opencode auth login</code> once in a terminal); in containers a
        secret with your provider's API key, such as ANTHROPIC_API_KEY. YOLO
        mode applies to tasks from other agents: its terminal ignores the flag.
      </>
    ),
  };
  const placeholders: Record<string, string> = {
    claude: "claude --model opus",
    codex: "codex --model o3",
    agy: "agy --sandbox",
    grok: "grok --model grok-4.6",
    opencode: "opencode --model anthropic/claude-sonnet-4-5",
  };

  const remoteHints: Record<RemoteControlAgent, string> = {
    claude:
      "Starts all Claude Code sessions with it, except those signing in with a token, which can't use it. For one chat only, turn it on below its message box.",
    codex:
      "Starts all Codex chats with it, to continue them from the ChatGPT app; terminals don't have it. Pair the app with a code from below a chat's message box. For one chat only, turn it on there.",
    agy: "Starts all Antigravity terminals with it, except those signing in with a Gemini API key, which can't use it. Chats don't have it.",
  };

  const open = builtIns.find((p) => p.id === selected);

  const dialogs = (
    <>
      <ErrorText>{error}</ErrorText>
      {editingClaude && (
        <ClaudeSettingsDialog
          settings={settings.claudeSettings}
          onClose={() => setEditingClaude(false)}
        />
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
    </>
  );

  if (open) {
    const remote =
      open.id in REMOTE_CONTROL_SETTING
        ? (open.id as RemoteControlAgent)
        : null;
    return (
      <Dialog title={agentTitle(open.id)} onClose={onClose} width={600}>
        <div className="-mt-2 flex items-center justify-between">
          <button
            onClick={() => setSelected(null)}
            className="flex items-center gap-1 text-[13px] text-muted hover:text-fg pointer-coarse:min-h-11"
          >
            <ChevronLeft size={14} />
            All agents
          </button>
          {defaultMark(open)}
        </div>

        <Group title="Command">
          <CommandField
            agent={open}
            placeholder={placeholders[open.id] ?? ""}
            onChange={setCommand(open)}
          />
          <Yolo agent={open} onChange={setCommand(open)} />
          {notes[open.id] && (
            <p className="text-xs leading-relaxed text-faint">
              {notes[open.id]}
            </p>
          )}
        </Group>

        {remote && (
          <Group title="Sessions">
            <Checkbox
              checked={settings[REMOTE_CONTROL_SETTING[remote]]}
              onChange={(on) => setRemoteControl(remote, on)}
              hint={remoteHints[remote]}
            >
              <span className="text-[13px]">
                Remote Control for every session
              </span>
            </Checkbox>
            {remote === "claude" && (
              <div className="flex items-center gap-3 max-md:flex-col max-md:items-start">
                <Button onClick={() => setEditingClaude(true)}>
                  <SlidersHorizontal size={12} />
                  Settings for isolated sessions…
                </Button>
                <span className="text-xs text-faint">
                  User Isolation, Docker (sbx), Docker, Podman, Apple containers
                </span>
              </div>
            )}
          </Group>
        )}

        {builtInAgents().some(
          (a) => a.executable === open.id && a.hasAccounts,
        ) && <AccountList agent={open.id} />}
        {dialogs}
      </Dialog>
    );
  }

  return (
    <>
      <Dialog title="Agents" onClose={onClose} width={600}>
        {!narrow && <OpenAs />}

        <ListCard
          title="Agents and accounts"
          action={
            <Button
              small
              onClick={() =>
                setEditing({
                  id: crypto.randomUUID(),
                  name: "",
                  command: "",
                  install: null,
                })
              }
            >
              <Plus size={12} />
              Add agent
            </Button>
          }
        >
          {[...builtIns, ...others].map((p) => {
            const builtIn = builtIns.includes(p);
            return (
              <AgentRow
                key={p.id}
                agent={p}
                accounts={builtIn ? accountsOf(settings, p.id).length : null}
                onOpen={() => (builtIn ? setSelected(p.id) : setEditing(p))}
                aside={
                  <>
                    {defaultMark(p)}
                    {!builtIn && (
                      <IconButton
                        label={`Remove ${p.name}`}
                        onClick={() =>
                          setProfiles((ps) => ps.filter((x) => x.id !== p.id))
                        }
                      >
                        <Trash2 size={13} />
                      </IconButton>
                    )}
                  </>
                }
              />
            );
          })}
        </ListCard>
        {others.length === 0 && (
          <p className="-mt-2 text-xs text-faint">
            Add any other command-line agent, such as Aider.
          </p>
        )}
        {dialogs}
      </Dialog>
      <WritingSettings />
    </>
  );
}

/** The agents as edited here, saved shortly after each change. Incomplete ones aren't saved. */
function useSavedProfiles(settings: AgentSettings) {
  const qc = useQueryClient();
  const [profiles, setProfiles] = useState(settings.profiles);
  const [chosenDefault, setDefaultId] = useState(settings.defaultProfile);
  const [error, setError] = useState<string | null>(null);
  const defaultId = profiles.some((p) => p.id === chosenDefault)
    ? chosenDefault
    : (profiles[0]?.id ?? null);

  const saved = useRef(
    JSON.stringify({
      profiles: settings.profiles,
      defaultProfile: settings.defaultProfile,
    }),
  );
  useEffect(() => {
    const complete = profiles
      .map((p) => ({ ...p, name: p.name.trim(), command: p.command.trim() }))
      .filter((p) => p.name && p.command);
    const snapshot = JSON.stringify({
      profiles: complete,
      defaultProfile: defaultId,
    });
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

const OPEN_AS = [
  { value: "chat", label: "Chat", icon: <MessageSquare size={13} /> },
  { value: "terminal", label: "Terminal", icon: <SquareTerminal size={13} /> },
] as const;

function OpenAs() {
  const agentView = useUi((s) => s.agentView);
  const setAgentView = useUi((s) => s.setAgentView);
  return (
    <div className="flex items-center justify-between gap-3">
      <span className="flex items-center gap-1.5 text-[13px]">
        Open agents as
        <InfoTip>
          For agents that can chat. The + menu opens this one; ⌥-click opens the
          other.
        </InfoTip>
      </span>
      <Segmented choices={OPEN_AS} value={agentView} onChange={setAgentView} />
    </div>
  );
}

function AgentRow({
  agent,
  accounts,
  onOpen,
  aside,
}: {
  agent: AgentProfile;
  accounts: number | null;
  onOpen: () => void;
  aside: ReactNode;
}) {
  return (
    <div className="flex items-center gap-2 px-3 py-2 hover:bg-hover pointer-coarse:py-0">
      <button
        onClick={onOpen}
        className="flex min-w-0 flex-1 items-center gap-2 text-left pointer-coarse:min-h-14"
      >
        <AgentIcon command={agent.command} />
        <span className="flex min-w-0 items-center gap-2 max-md:flex-col max-md:items-start max-md:gap-0.5">
          <span className="flex max-w-full min-w-0 items-center gap-2">
            <span className="truncate text-[13px] font-medium max-md:text-[15px]">
              {agent.name || agentTitle(agent.id)}
            </span>
            {isYolo(agent.command) && <YoloBadge />}
          </span>
          <span className="max-w-full truncate text-[11px] text-faint max-md:text-[12px]">
            {accounts === null
              ? agent.command
              : accounts === 0
                ? "no accounts"
                : plural(accounts, "account")}
          </span>
        </span>
      </button>
      {aside}
      <ChevronRight size={13} className="shrink-0 text-faint" />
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

function Yolo({
  agent,
  onChange,
}: {
  agent: AgentProfile;
  onChange: (command: string) => void;
}) {
  const flag = skipPermissionsFlag(agent.command);
  if (!flag) return null;
  return (
    <Checkbox
      checked={isYolo(agent.command)}
      onChange={(on) => onChange(withSkipPermissions(agent.command, on))}
      hint={
        <>
          Adds <span className="font-mono">{flag}</span>: no permission prompts.
          Best with isolation.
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
    if (complete)
      onSave({
        ...agent,
        name: name.trim(),
        command: command.trim(),
        install: install.trim() || null,
      });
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
          <Input
            autoFocus
            value={name}
            onChange={(e) => setName(e.target.value)}
            placeholder="Aider"
          />
        </Field>
        <Field
          label="Command"
          hint="Runs in the worktree through your login shell."
        >
          <Input
            value={command}
            onChange={(e) => setCommand(e.target.value)}
            placeholder="aider --model sonnet"
            className="font-mono text-xs"
          />
        </Field>
        <Field
          label="Install command"
          hint="Optional. Installs the agent in sandboxes and containers."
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
