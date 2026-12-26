export type Activity = "working" | "waiting" | "idle";

export type SessionState = { kind: "running" } | { kind: "exited"; code: number };

export interface ModelUsage {
  model: string;
  input: number;
  output: number;
  /** All cache writes, including the 1-hour ones. */
  cacheWrite: number;
  cacheWrite1h: number;
  cacheRead: number;
}

export interface ChatQuestion {
  question: string;
  header: string | null;
  options: { label: string; description: string | null }[];
  multiSelect: boolean;
}

export interface BackgroundTask {
  id: string;
  /** Such as `local_bash` or `local_agent`. */
  kind: string;
  description: string;
}

/** `off`, `connecting`, or the agent's own connection state; others are shown as they come. */
export type RemoteControlState =
  | "off"
  | "connecting"
  | "ready"
  | "connected"
  | "reconnecting"
  | "errored"
  | (string & {});

/** The "Remote Control for every session" setting of each agent that has one, by executable. */
export const REMOTE_CONTROL_SETTING = {
  claude: "remoteControl",
  codex: "codexRemoteControl",
  agy: "agyRemoteControl",
} as const;
export type RemoteControlAgent = keyof typeof REMOTE_CONTROL_SETTING;

export interface RemoteControl {
  state: RemoteControlState;
  url: string | null;
  /** Devices join with a pairing code instead of a link, as Codex's do. */
  pairing: boolean;
  pairingCode: string | null;
  /** In Unix seconds. */
  pairingExpires: number | null;
}

/** Status words the agent reports between tool calls; others are shown as they come. */
export type AgentStatusKind = "requesting" | "thinking" | "writing" | "tool" | "compacting" | (string & {});

/** What happened in a chat session, the same for every agent. `parent` names the tool call a
 * subagent works for. */
export type ChatEvent = (
  | { type: "session"; model: string | null; permissionMode: string | null; effort: string | null }
  | { type: "options"; models: ModelChoice[]; permissionModes: string[] }
  | { type: "commands"; commands: ChatCommand[] }
  | { type: "user"; id: string | null; text: string; attachments: SentAttachment[] }
  | { type: "userRead"; id: string }
  | { type: "textDelta"; id: string; text: string; parent: string | null }
  | { type: "text"; id: string; text: string; parent: string | null }
  | { type: "toolCall"; id: string; name: string; input: unknown; parent: string | null }
  | { type: "toolResult"; id: string; output: string; images?: SentAttachment[]; isError: boolean; parent: string | null }
  | { type: "toolProgress"; id: string; text: string }
  | { type: "permission"; requestId: string; tool: string; input: unknown; questions: ChatQuestion[] }
  | { type: "permissionResolved"; requestId: string; allowed: boolean; elsewhere: boolean }
  | { type: "notice"; text: string }
  | { type: "status"; status: AgentStatusKind; tool: string | null }
  | { type: "backgroundTasks"; tasks: BackgroundTask[] }
  | { type: "suggestion"; text: string }
  | { type: "turnEnded"; ok: boolean; interrupted: boolean; error: string | null }
  | { type: "exited"; code: number; error: string | null }
) & {
  /** When worki recorded the event, in Unix milliseconds. */
  at?: number;
};

export type DictationEvent = { type: "text"; text: string; done: boolean } | { type: "failed"; message: string };

export interface ChatCommand {
  trigger: string;
  description: string | null;
  argumentHint: string | null;
}

export interface ModelChoice {
  /** What to switch to, such as an alias like `opus`. */
  value: string;
  /** The model it currently means. */
  model: string | null;
  label: string;
  description: string | null;
  effortLevels: string[];
}

export interface AgentOptions {
  models: ModelChoice[];
  permissionModes: string[];
}

/** What the conversation shows of an attachment; `image` names one of the session's images, for `chatImage`. */
export interface SentAttachment {
  name: string;
  image: number | null;
}

/** A file worki reads and sends along, what the page read itself (an image in base64, or a text
 * file), or a file `saveAttachment` put where the agent runs. */
export type ChatAttachment =
  | { kind: "file"; path: string }
  | { kind: "image"; name: string; mediaType: string; data: string }
  | { kind: "text"; name: string; text: string }
  | { kind: "saved"; name: string; path: string };

export type ChatSetting =
  | { kind: "model"; value: string }
  | { kind: "permissionMode"; value: string }
  | { kind: "effort"; value: string }
  | { kind: "remoteControl"; value: boolean }
  | { kind: "remotePairing" };

export type PermissionAnswer =
  | { kind: "allow" }
  | { kind: "deny"; message: string | null }
  | { kind: "answers"; answers: Record<string, string> };

/** How worki talks to a session: through a terminal, or the agent's JSON protocol. */
export type SessionKind = "terminal" | "chat";

export interface OpenRequest {
  id: string;
  tool: string;
  /** The command a shell tool runs, or the file an edit writes. */
  subject: string | null;
  questions: boolean;
}

export interface SessionInfo {
  id: string;
  kind: SessionKind;
  worktreePath: string;
  profileId: string | null;
  title: string;
  runAs: string | null;
  /** Keeps running on its host when the connection ends; can be reconnected. */
  resumable: boolean;
  /** The worktree's shell in the terminal panel, not a session tab. */
  panel: boolean;
  state: SessionState;
  activity: Activity;
  /** Text of the agent's last notification while it waits. */
  attention: string | null;
  /** The permission request a chat agent waits on first. */
  request: OpenRequest | null;
  createdAt: number;
  /** Tokens the agent's current conversation used, per model (Claude Code only). */
  usage: ModelUsage[];
  /** Model, effort, context and the like, as the agent last reported them (Claude Code only). */
  agent: AgentState;
  /** Who the session's environment is signed in as, checked when it started. */
  account: Account | null;
  /** The PTY's size, as the last resize set it; null for a chat. */
  size: { cols: number; rows: number } | null;
  /** When `activity` or `state` last changed, in Unix milliseconds. */
  stateSince: number;
}

export interface AgentState {
  model: string | null;
  effort: string | null;
  fastMode: boolean | null;
  thinking: boolean | null;
  permissionMode: string | null;
  /** Share of the context window in use, in percent. */
  contextUsed: number | null;
  contextSize: number | null;
  costUsd: number | null;
  outputStyle: string | null;
  version: string | null;
  /** Only reported by chat agents that can be continued from another device. */
  remoteControl: RemoteControl | null;
  /** Who the agent is signed in as; only chat agents report it. */
  account: Account | null;
}

export interface Account {
  email: string | null;
  plan: string | null;
  organization: string | null;
  /** Signed in with a token rather than a login, which may not tell whose account it is. */
  token: boolean;
  /** The name the user gave that token when signing in with it. */
  tokenName: string | null;
}
