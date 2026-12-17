import { platform } from "./platform";
import { call, Channel } from "./transport";

export type Isolation =
  | { kind: "none" }
  | { kind: "macUser"; user: string }
  | { kind: "dockerSandbox"; template?: string | null }
  | { kind: "docker"; image: string }
  | { kind: "podman"; image: string }
  | { kind: "appleContainer"; image: string }
  | ({ kind: "ssh" } & Remote);
/** Isolations for agents on this Mac. */
export type LocalIsolation = Exclude<Isolation, { kind: "ssh" }>;
export type ProjectIsolation = { kind: "inherit" } | LocalIsolation;

export interface Remote {
  host: string;
  /** Unset uses ~/.ssh/config or your local user name. */
  user: string | null;
  /** Unset uses ~/.ssh/config or 22. */
  port: number | null;
  keepAlive: boolean;
  /** The saved host the connection settings come from. */
  hostId?: string | null;
}

export type SshAddress = Pick<Remote, "host" | "user" | "port">;

export interface SshHost {
  id: string;
  name: string;
  host: string;
  user: string | null;
  port: number | null;
}

/** `user@host:port`, leaving out what isn't set (matches the backend's naming). */
export function remoteLabel(r: Pick<Remote, "host" | "user" | "port">): string {
  return `${r.user ? `${r.user}@` : ""}${r.host}${r.port ? `:${r.port}` : ""}`;
}

export interface IsolationSettings {
  default: Isolation;
  stopOnQuit: boolean;
  /** For new containers and sandboxes; projects can override each field. */
  resources: Resources;
}

/** Unset fields use the engine's default. */
export interface Resources {
  cpus?: number | null;
  memoryGb?: number | null;
}

export type Fix = "provision" | "prepare" | "grantAccess" | "buildImage";

export interface Check {
  id: string;
  label: string;
  ok: boolean;
  detail: string | null;
  fix: Fix | null;
}

export const DEFAULT_AGENT_USER = "_worki";
/** Built locally by Set up for Docker, Podman and Apple containers. */
export const DEFAULT_CONTAINER_IMAGE = "worki-agent:1";

export interface OpenerApp {
  id: string;
  name: string;
  path: string;
}

export function defaultOpener(settings: OpenerSettings | undefined): OpenerApp | undefined {
  return settings?.apps.find((a) => a.id === settings.defaultApp) ?? settings?.apps[0];
}

export interface OpenerSettings {
  apps: OpenerApp[];
  defaultApp: string | null;
}

export interface AgentStatus {
  profileId: string;
  name: string;
  executable: string;
  envPath: string | null;
  hostPath: string | null;
  canShare: boolean;
  auth: { secret: string; set: boolean } | null;
}

export function isolationLabel(i: Isolation): string {
  if (i.kind === "none") return `This ${platform.host}, not isolated`;
  if (i.kind === "macUser") return `User Isolation · ${i.user}`;
  if (i.kind === "ssh") return `SSH · ${remoteLabel(i)}`;
  if (i.kind === "docker") return `Docker · ${i.image}`;
  if (i.kind === "podman") return `Podman · ${i.image}`;
  if (i.kind === "appleContainer") return `Apple containers · ${i.image}`;
  return i.template ? `Docker (sbx) · ${i.template}` : "Docker (sbx)";
}

export interface Project {
  id: string;
  name: string;
  repoPath: string;
  /** A plain folder has no git: one workspace, the folder itself, and no branches or pull requests. */
  kind: "git" | "folder";
  worktreeRoot: string;
  defaultBase: string;
  isolation: ProjectIsolation;
  setupScript: string | null;
  remote: Remote | null;
}

/** Where a project's agents run: its own host for remote projects, else its isolation. */
export function projectIsolation(project: Project, global: Isolation): Isolation {
  if (project.remote) return { kind: "ssh", ...project.remote };
  return project.isolation.kind === "inherit" ? global : project.isolation;
}

export interface ProjectPatch {
  name?: string;
  worktreeRoot?: string;
  defaultBase?: string;
  isolation?: ProjectIsolation;
  setupScript?: string;
  remote?: Remote;
}

export interface Worktree {
  path: string;
  branch: string | null;
  /** What the branch was started from, when worki created it. */
  base: string | null;
  head: string;
  isMain: boolean;
  locked: boolean;
  prunable: boolean;
}

export interface ChangedFile {
  path: string;
  code: string;
  /** Lines added and removed; null for binary files or when they couldn't be counted. */
  lines: { added: number; removed: number } | null;
}

export interface BranchChanges {
  base: string;
  files: ChangedFile[];
  insertions: number;
  deletions: number;
  commits: number;
  behind: number;
}

export interface WorktreeStatus {
  changedFiles: ChangedFile[];
  insertions: number;
  deletions: number;
  ahead: number;
  behind: number;
  upstream: string | null;
  conflicts: string[];
  stopped: GitOperation | null;
}

export type GitOperation = "merge" | "rebase" | "cherryPick" | "revert";

export interface SetupScripts {
  project: string | null;
  repoFile: string | null;
}

export type LogLine =
  | { stream: "info"; line: string }
  | { stream: "stdout"; line: string }
  | { stream: "stderr"; line: string }
  | { stream: "command"; line: string };

/** An operation that can take a while, with the steps it logged (see `activity.rs`). */
export interface Operation {
  id: number;
  title: string;
  projectId: string | null;
  worktreePath: string | null;
  status: "running" | "done" | "failed";
  startedAt: number;
  finishedAt: number | null;
  error: string | null;
  lines: LogLine[];
}

export interface CreatedWorktree {
  worktree: Worktree;
  setupError: string | null;
}

export interface CommitInfo {
  sha: string;
  subject: string;
  author: string;
  time: number;
}

export type BaseUpdate = { kind: "upToDate" } | { kind: "updated" } | { kind: "conflicts"; files: string[] };

/** An open pull request the user wrote, or one they review: asked to, or already did. */
export interface OpenPullRequest {
  number: number;
  title: string;
  url: string;
  author: string;
  /** The branch with the changes. */
  branch: string;
  /** The branch it merges into. */
  base: string;
  /** Approved by the reviews the base branch requires. */
  approved: boolean;
  /** The user wrote it; otherwise they review it. */
  authored: boolean;
}

export interface PullRequest {
  number: number;
  title: string;
  url: string;
  state: "OPEN" | "CLOSED" | "MERGED";
  isDraft: boolean;
  /** The branch it merges into. */
  base: string;
  checksPassed: number;
  checksFailed: number;
  checksPending: number;
}

export interface FailedCheck {
  name: string;
  url: string;
  description: string;
  /** The end of the failed GitHub Actions job's log, around its error. */
  log: string | null;
}

export interface PrComment {
  path: string;
  line: number | null;
  side: "new" | "old";
  author: string;
  body: string;
}

export interface AgentProfile {
  id: string;
  name: string;
  command: string;
  install: string | null;
}

/** An agent worki knows and offers from the start, with accounts of worki's own. */
export interface BuiltInAgent {
  executable: string;
  title: string;
  canChat: boolean;
  skipPermissions: string;
  /** Whose account signing in asks for, when it isn't the agent's maker's. */
  provider: string | null;
}

let builtIns: BuiltInAgent[] = [];

/** Loads the built-in agents once, before anything renders. */
export async function loadBuiltInAgents() {
  builtIns = await call<BuiltInAgent[]>("built_in_agents");
}

/** The built-in agents, in the order worki shows them. */
export const builtInAgents = (): readonly BuiltInAgent[] => builtIns;

export const executableOf = (command: string) => command.trim().split(/\s+/)[0];

const builtInOf = (command: string) => builtIns.find((a) => a.executable === executableOf(command));

/** A built-in agent's name, or the executable itself for others. */
export const agentTitle = (executable: string) => builtInOf(executable)?.title ?? executable;

/** Agents worki can run as a chat instead of in a terminal. */
export function canChat(profile: AgentProfile): boolean {
  return builtInOf(profile.command)?.canChat ?? false;
}

/** The flag an agent takes to run without permission prompts, for agents that have one. */
export function skipPermissionsFlag(command: string): string | null {
  return builtInOf(command)?.skipPermissions ?? null;
}

export function isYolo(command: string | undefined): boolean {
  const flag = command && skipPermissionsFlag(command);
  return !!flag && command.split(/\s+/).includes(flag);
}

/** `command` with the agent's skip-permissions flag added or removed. */
export function withSkipPermissions(command: string, on: boolean): string {
  const flag = skipPermissionsFlag(command);
  if (!flag) return command;
  const words = command.trim().split(/\s+/).filter((w) => w !== flag);
  return (on ? [...words, flag] : words).join(" ");
}

/** A commit an agent proposes: its message and which of the files to commit. */
export interface CommitDraft {
  message: string;
  files: string[];
}

export type SnapshotEngine = "dockerSandbox" | "docker" | "podman" | "appleContainer";

/** A saved environment snapshot, with the settings that start new environments from it. */
export interface Snapshot {
  engine: SnapshotEngine;
  name: string;
  /** Unix seconds, when the engine says. */
  created: number | null;
  /** Bytes, when the engine says. */
  size: number | null;
  usedBy: string[];
}

/** How worki runs an agent once in the background to write a text. */
export interface Writer {
  /** The Claude session whose conversation `{fork}` copies. */
  fork: string | null;
  /** Command with `{fork}` and `{prompt}` placeholders; null uses `DEFAULT_WRITER_COMMAND`. */
  command: string | null;
}

export const DEFAULT_WRITER_COMMAND =
  'claude --model haiku {fork} --no-session-persistence --tools "" --strict-mcp-config --disable-slash-commands -p {prompt}';

export interface AgentSettings {
  profiles: AgentProfile[];
  defaultProfile: string | null;
  /** Secret names per isolation scope (see `scopeKey`). */
  secrets: Record<string, string[]>;
  /** Variables that aren't secret, by scope ("global", "project:<id>"), then name. */
  variables: Record<string, Record<string, string>>;
  remoteControl: boolean;
  codexRemoteControl: boolean;
  agyRemoteControl: boolean;
  /** Claude Code settings passed to sessions in isolated environments. */
  claudeSettings: JsonObject;
  accounts: AgentAccount[];
  /** The account each agent's projects use unless they pick another, by agent. */
  defaultAccounts: Partial<Record<AccountAgent, string>>;
  /** By agent, then project id: the account the project picked, or `null` for none. */
  accountChoices: Partial<Record<AccountAgent, Record<string, string | null>>>;
  /** How a project's Claude Code sessions sign in to its account, by project id, where it isn't `folder`. */
  projectSignIn: Record<string, AccountSignIn>;
}

/** The executable of a built-in agent, which worki keeps logins of its own for. */
export type AccountAgent = string;

/** An agent's login of worki's own that projects can pick; its email is read after signing in. */
export interface AgentAccount {
  id: string;
  agent: AccountAgent;
  email: string | null;
  /** Claude Code's plan and organization. */
  plan?: string | null;
  organization?: string | null;
  /** Who its login was last found to sign in as, when that isn't who it was signed in as. */
  signedInAs?: string;
}

/** The account of `agent` a project uses: its own choice, else the agent's default. */
export const accountsOf = (settings: AgentSettings | undefined, agent: AccountAgent): AgentAccount[] =>
  settings?.accounts.filter((a) => a.agent === agent) ?? [];

export function accountOf(settings: AgentSettings, agent: AccountAgent, projectId: string): string | null {
  const chosen = settings.accountChoices[agent] ?? {};
  return projectId in chosen ? chosen[projectId] : (settings.defaultAccounts[agent] ?? null);
}

/** The account of `agent` the project picked itself, leaving out the default. */
export const chosenAccountOf = (settings: AgentSettings, agent: AccountAgent, projectId: string): string | null =>
  settings.accountChoices[agent]?.[projectId] ?? null;

/** Where accounts sign a project's sessions in: in its containers, on this Mac as you, or nowhere
 * (as another Mac user, or over SSH). */
export type AccountPlace = "container" | "mac";

export const accountPlace = (isolation: Isolation): AccountPlace | null =>
  isContainer(isolation) ? "container" : isolation.kind === "none" ? "mac" : null;

/** `folder`: the account's login, shared with the account's other projects. `token`: the
 * account's `claude setup-token` token. `session`: no account; sessions sign in themselves. */
export type AccountSignIn = "folder" | "token" | "session";

/** Who shares a set of files: all the project's worktrees, or each its own. */
export type FilesScope = "project" | "worktree";

/** The secrets scope of a project's own secrets (see `secrets::project_scope`). */
export const projectScope = (projectId: string) => `project:${projectId}`;

/** The Claude Code account a project's sessions use. */
export const claudeAccountOf = (settings: AgentSettings, projectId: string) => accountOf(settings, "claude", projectId);

/** How a project's Claude Code sessions sign in: its own choice, signing in themselves without an account. */
export const signInOf = (settings: AgentSettings, projectId: string): AccountSignIn =>
  claudeAccountOf(settings, projectId) ? (settings.projectSignIn[projectId] ?? "folder") : "session";

/** How a project's Claude sessions on the Mac sign in: with the account's token when the project
 * picked it, else with the Mac's own login, which lives in the Keychain. */
export const macSignInOf = (settings: AgentSettings, projectId: string): AccountSignIn =>
  claudeAccountOf(settings, projectId) && settings.projectSignIn[projectId] === "token" ? "token" : "session";

/** The account `agent` signs the project's sessions in with at `place`; on the Mac only one the project
 * picked itself, since the default would replace the agent's own login there. */
export function usedAccountOf(
  settings: AgentSettings,
  agent: AccountAgent,
  projectId: string,
  place: AccountPlace,
): string | null {
  if (agent === "claude") {
    const signIn = place === "mac" ? macSignInOf(settings, projectId) : signInOf(settings, projectId);
    return signIn === "session" ? null : claudeAccountOf(settings, projectId);
  }
  return place === "mac" ? chosenAccountOf(settings, agent, projectId) : accountOf(settings, agent, projectId);
}

/** The account each of the project's agents signs in with, in built-in order, leaving out agents without one. */
export function projectAccounts(
  project: Project,
  agents: AgentSettings,
  isolation: IsolationSettings,
): { agent: AccountAgent; account: AgentAccount }[] {
  const place = accountPlace(projectIsolation(project, isolation.default));
  if (!place) return [];
  return builtIns.flatMap(({ executable: agent }) => {
    const id = usedAccountOf(agents, agent, project.id, place);
    const account = agents.accounts.find((a) => a.id === id);
    return account ? [{ agent, account }] : [];
  });
}

/** The project `worktree` (a path) belongs to: its main checkout or one of its worktrees. */
export const projectOfWorktree = (projects: Project[], worktree: string) =>
  projects.find((p) => worktree === p.repoPath || worktree.startsWith(`${p.worktreeRoot}/`));

/** The local projects that sign in with `accountId`'s login, sharing it. */
export function loginSharers(settings: AgentSettings, projects: Project[], accountId: string | null): Project[] {
  return projects.filter(
    (p) => !p.remote && claudeAccountOf(settings, p.id) === accountId && signInOf(settings, p.id) === "folder",
  );
}

/** What a project's containers and sandboxes get besides its worktree. */
export interface ProjectEnvironment {
  /** One folder all the project's worktrees share, at `/worki/project` (`$WORKI_PROJECT_DIR`). */
  sharedFolder: boolean;
  /** Whether the project's Claude Code settings, CLAUDE.md and skills are shared by its worktrees. */
  claudeFiles: FilesScope;
  /** Over the global resources, field by field. */
  resources: Resources;
  delegation: DelegationAccess;
}

/** Which other projects' agents may run tasks in a project's worktrees. Its own agents always may. */
export type DelegationAccess = { kind: "none" } | { kind: "all" } | { kind: "projects"; projects: string[] };

export type LoginEvent =
  | { kind: "url"; url: string }
  | { kind: "output"; line: string }
  /** The code to enter on the sign-in page, for a sign-in that takes nothing back. */
  | { kind: "code"; code: string };

type ImageIsolation = Extract<Isolation, { image: string }>;

/** Container isolations that start from an image (Docker Sandboxes start from a template). */
export function hasImage<T extends ProjectIsolation>(i: T | null | undefined): i is T & ImageIsolation {
  return i?.kind === "docker" || i?.kind === "podman" || i?.kind === "appleContainer";
}

/** Each worktree gets its own container or sandbox, which can be snapshotted and share an account. */
export function isContainer(i: Isolation | ProjectIsolation | null | undefined): boolean {
  return i?.kind === "dockerSandbox" || hasImage(i as ProjectIsolation | null | undefined);
}

export type JsonObject = { [key: string]: unknown };

export function scopeKey(i: Isolation): string {
  if (i.kind === "none") return "none";
  if (i.kind === "macUser") return `macUser:${i.user}`;
  if (i.kind === "ssh") return `ssh:${remoteLabel(i)}`;
  if (hasImage(i)) return i.kind;
  return "dockerSandbox";
}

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

/** What the conversation shows of an attachment; `image` names one of the session's images, for `chatImage`. */
export interface SentAttachment {
  name: string;
  image: number | null;
}

/** A file worki reads and sends along, or an image pasted from the clipboard (base64). */
export type ChatAttachment =
  | { kind: "file"; path: string }
  | { kind: "image"; name: string; mediaType: string; data: string };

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

/** When a job runs: every `minutes`, or at `at` (HH:MM, local time) on `days` (0 = Monday). */
export type JobSchedule = { kind: "interval"; minutes: number } | { kind: "days"; days: number[]; at: string };

/** Where a run of a job in a git project works; a folder project has only the folder. */
export type JobPlace = { kind: "fresh"; base: string | null } | { kind: "same" } | { kind: "main" };

export interface JobSpec {
  name: string;
  prompt: string;
  profileId: string;
  model: string | null;
  effort: string | null;
  permissionMode: string | null;
  schedule: JobSchedule;
  place: JobPlace;
  isolation: ProjectIsolation;
  /** Run once at start when the run was due while worki was closed. */
  catchUp: boolean;
}

export interface Job extends JobSpec {
  id: string;
  /** Unique in its project; the job's branches start with `job/<key>/`. */
  key: string;
  projectId: string;
  enabled: boolean;
  nextRunAt: number | null;
  worktreePath: string | null;
  createdAt: number;
}

export type RunStatus = "running" | "waiting" | "done" | "failed" | "skipped";

export interface JobRun {
  id: string;
  jobId: string;
  startedAt: number;
  finishedAt: number | null;
  status: RunStatus;
  message: string | null;
  sessionId: string | null;
  worktreePath: string | null;
  seen: boolean;
}

export interface JobOverview extends Job {
  runs: JobRun[];
}

export function runNeedsUser(run: JobRun): boolean {
  return !run.seen && (run.status === "waiting" || run.status === "failed");
}

type DialogKind = "info" | "warning" | "error";
type FileFilter = { name: string; extensions: string[] };
export type FileOptions = { title?: string; defaultPath?: string; filters?: FileFilter[]; directory?: boolean; multiple?: boolean };

export const api = {
  listProjects: () => call<Project[]>("list_projects"),
  askDialog: (message: string, options: { title?: string; kind?: DialogKind; okLabel?: string }) =>
    call<boolean>("ask_dialog", { message, options }),
  showMessage: (message: string, options: { title?: string; kind?: DialogKind }) =>
    call<void>("show_message", { message, options }),
  openDialog: (options: FileOptions) => call<string[]>("open_dialog", { options }),
  saveDialog: (options: FileOptions) => call<string | null>("save_dialog", { options }),
  openUrl: (url: string) => call<void>("open_url", { url }),
  revealPath: (path: string) => call<void>("reveal_path", { path }),
  showNotification: (title: string, body: string) => call<void>("show_notification", { title, body }),
  setBadgeCount: (count: number | null) => call<void>("set_badge_count", { count }),
  setWindowTheme: (theme: "light" | "dark" | null) => call<void>("set_window_theme", { theme }),
  checkUpdate: () => call<{ version: string } | null>("check_update"),
  installUpdate: (onProgress: (share: number | null) => void) => {
    const channel = new Channel<number | null>();
    channel.onmessage = onProgress;
    return call<void>("install_update", { onProgress: channel });
  },
  reorderProjects: (ids: string[]) => call<void>("reorder_projects", { ids }),
  addProject: (path: string) => call<Project>("add_project", { path }),
  addRemoteProject: (remote: Remote, path: string, password: string | null) =>
    call<Project>("add_remote_project", { remote, path, password }),
  sshHosts: () => call<SshHost[]>("ssh_hosts"),
  saveSshHost: (host: SshHost, password: string | null) => call<SshHost>("save_ssh_host", { host, password }),
  deleteSshHost: (id: string) => call<void>("delete_ssh_host", { id }),
  sshPasswordSet: ({ host, user, port }: SshAddress) => call<boolean>("ssh_password_set", { host, user, port }),
  setSshPassword: ({ host, user, port }: SshAddress, password: string | null) =>
    call<void>("set_ssh_password", { host, user, port, password }),
  updateProject: (id: string, patch: ProjectPatch) => call<Project>("update_project", { id, patch }),
  /** Resolves to a warning when the isolation cleanup had to be skipped. */
  removeProject: (id: string) => call<string | null>("remove_project", { id }),
  setupScripts: (id: string) => call<SetupScripts>("setup_scripts", { id }),
  listWorktrees: (projectId: string) => call<Worktree[]>("list_worktrees", { projectId }),
  listBranches: (projectId: string) => call<string[]>("list_branches", { projectId }),
  worktreeStatus: (path: string) => call<WorktreeStatus>("worktree_status", { path }),
  fileDiff: (worktreePath: string, file: string, base: string | null) =>
    call<string>("file_diff", { worktreePath, file, base }),
  commitChanges: (worktreePath: string, files: string[], message: string) =>
    call<string>("commit_changes", { worktreePath, files, message }),
  branchLog: (worktreePath: string, base: string | null) => call<CommitInfo[]>("branch_log", { worktreePath, base }),
  updateFromBase: (worktreePath: string, base: string) => call<BaseUpdate>("update_from_base", { worktreePath, base }),
  pullRequest: (worktreePath: string) => call<PullRequest | null>("pull_request", { worktreePath }),
  setPullRequestBase: (worktreePath: string, number: number, base: string) =>
    call<void>("set_pull_request_base", { worktreePath, number, base }),
  createPullRequest: (worktreePath: string, base: string, title: string, body: string, draft: boolean) =>
    call<PullRequest>("create_pull_request", { worktreePath, base, title, body, draft }),
  draftPullRequest: (worktreePath: string, base: string, instructions: string, writer: Writer) =>
    call<{ title: string; body: string }>("draft_pull_request", { worktreePath, base, instructions, writer }),
  draftCommits: (worktreePath: string, files: string[], instructions: string, writer: Writer) =>
    call<CommitDraft[]>("draft_commits", { worktreePath, files, instructions, writer }),
  compareBase: (worktreePath: string, base: string) => call<string>("compare_base", { worktreePath, base }),
  retargetBranch: (worktreePath: string, branch: string, base: string) =>
    call<void>("retarget_branch", { worktreePath, branch, base }),
  fetchRemote: (worktreePath: string) => call<void>("fetch_remote", { worktreePath }),
  pushBranch: (worktreePath: string) => call<void>("push_branch", { worktreePath }),
  prReviewComments: (worktreePath: string, number: number) =>
    call<PrComment[]>("pr_review_comments", { worktreePath, number }),
  githubImage: (worktreePath: string, url: string) => call<string>("github_image", { worktreePath, url }),
  prFailedChecks: (worktreePath: string, number: number) =>
    call<FailedCheck[]>("pr_failed_checks", { worktreePath, number }),
  environmentTemplates: (isolation: Isolation) => call<string[]>("environment_templates", { isolation }),
  snapshots: () => call<Snapshot[]>("snapshots"),
  snapshotCleanup: () => call<string>("snapshot_cleanup"),
  setSnapshotCleanup: (script: string) => call<void>("set_snapshot_cleanup", { script }),
  writeClipboard: (text: string) => call<void>("write_clipboard", { text }),
  saveFile: (path: string, contents: Uint8Array) => call<void>("save_file", { path, contents: Array.from(contents) }),
  deleteSnapshot: (engine: SnapshotEngine, name: string) => call<void>("delete_snapshot", { engine, name }),
  saveEnvironmentTemplate: (projectId: string, worktreePath: string, tag: string, useForProject: boolean) =>
    call<Project>("save_environment_template", { projectId, worktreePath, tag, useForProject }),
  branchChanges: (worktreePath: string, base: string) =>
    call<BranchChanges>("branch_changes", { worktreePath, base }),
  createWorktree: (
    projectId: string,
    req: { name: string; base: string; runSetup: boolean; isolation: ProjectIsolation },
  ) => call<CreatedWorktree>("create_worktree", { projectId, req }),
  openPullRequests: (projectId: string, onlyRequested: boolean) =>
    call<OpenPullRequest[]>("open_pull_requests", { projectId, onlyRequested }),
  createPrWorktree: (projectId: string, req: { number: number; branch: string; base: string }) =>
    call<CreatedWorktree>("create_pr_worktree", { projectId, req }),
  activities: () => call<Operation[]>("activities"),
  warmWorktree: (projectId: string, worktreePath: string) =>
    call<void>("warm_worktree", { projectId, worktreePath }),
  removeWorktree: (projectId: string, req: { path: string; force: boolean; deleteBranch: boolean }) =>
    call<void>("remove_worktree", { projectId, req }),
  agentSettings: () => call<AgentSettings>("agent_settings"),
  saveAgentProfiles: (profiles: AgentProfile[], defaultProfile: string | null) =>
    call<void>("save_agent_profiles", { profiles, defaultProfile }),
  setRemoteControl: (agent: RemoteControlAgent, enabled: boolean) =>
    call<void>("set_remote_control", { agent, enabled }),
  keepAwake: () => call<boolean>("keep_awake"),
  setKeepAwake: (on: boolean) => call<void>("set_keep_awake", { on }),
  /** The sign-in link while browsers may use the desktop app, else null. */
  browserAccess: () => call<string | null>("browser_access"),
  setBrowserAccess: (on: boolean) => call<string | null>("set_browser_access", { on }),
  browserRemote: () => call<boolean>("browser_remote"),
  setBrowserRemote: (on: boolean) => call<null>("set_browser_remote", { on }),
  setClaudeSettings: (settings: JsonObject) => call<void>("set_claude_settings", { settings }),
  hostClaudeSettings: () => call<JsonObject>("host_claude_settings"),
  defaultClaudeSettings: () => call<JsonObject>("default_claude_settings"),

  listJobs: () => call<JobOverview[]>("list_jobs"),
  jobRuns: (jobId: string) => call<JobRun[]>("job_runs", { jobId }),
  saveJob: (id: string | null, projectId: string, spec: JobSpec, enabled: boolean) =>
    call<Job>("save_job", { id, projectId, spec, enabled }),
  deleteJob: (id: string) => call<void>("delete_job", { id }),
  setJobEnabled: (id: string, enabled: boolean) => call<Job>("set_job_enabled", { id, enabled }),
  runJobNow: (id: string) => call<JobRun>("run_job_now", { id }),
  dismissJobRun: (id: string) => call<void>("dismiss_job_run", { id }),
  nextJobRun: (schedule: JobSchedule) => call<number | null>("next_job_run", { schedule }),

  listSessions: () => call<SessionInfo[]>("list_sessions"),
  /** Starts an agent as a chat; `attachSession` then streams one `ChatEvent` as JSON per line. */
  spawnChatSession: (projectId: string, worktreePath: string, profileId: string, resumeId: string | null = null) =>
    call<SessionInfo>("spawn_chat_session", { projectId, worktreePath, profileId, resumeId }),
  /** An image sent in a chat session, as a data URL. */
  chatImage: (id: string, image: number) => call<string>("chat_image", { id, image }),
  sendChatMessage: (id: string, text: string, attachments: ChatAttachment[] = []) =>
    call<void>("send_chat_message", { id, text, attachments }),
  answerChatPermission: (id: string, requestId: string, answer: PermissionAnswer) =>
    call<void>("answer_chat_permission", { id, requestId, answer }),
  interruptChat: (id: string) => call<void>("interrupt_chat", { id }),
  /** Moves the agent's foreground commands to the background, so it reads queued messages now. */
  backgroundChatCommands: (id: string) => call<void>("background_chat_commands", { id }),
  stopChatTasks: (id: string, taskIds: string[]) => call<void>("stop_chat_tasks", { id, taskIds }),
  /** The command that continues the session in the user's own terminal, where it ran. */
  sessionContinueCommand: (id: string) => call<string>("session_continue_command", { id }),
  changeChatSetting: (id: string, setting: ChatSetting) => call<void>("change_chat_setting", { id, setting }),
  spawnSession: (
    projectId: string,
    worktreePath: string,
    profileId: string | null,
    cols: number,
    rows: number,
    resumeId: string | null = null,
    prompt: string | null = null,
  ) => call<SessionInfo>("spawn_session", { projectId, worktreePath, profileId, resumeId, prompt, cols, rows }),
  /** The user's own shell in the worktree, outside its isolation, for the terminal panel. */
  spawnWorktreeShell: (projectId: string, worktreePath: string, cols: number, rows: number) =>
    call<SessionInfo>("spawn_worktree_shell", { projectId, worktreePath, cols, rows }),
  attachSession: (id: string, onData: (bytes: Uint8Array) => void) => {
    const channel = new Channel<Uint8Array | number[]>();
    channel.onmessage = (data) => onData(new Uint8Array(data));
    return call<number>("attach_session", { id, onData: channel });
  },
  dictationAccess: () => call<boolean>("dictation_access"),
  startDictation: (onEvent: (event: DictationEvent) => void) => {
    const channel = new Channel<DictationEvent>();
    channel.onmessage = onEvent;
    return call<void>("start_dictation", { onEvent: channel });
  },
  stopDictation: () => call<void>("stop_dictation"),
  cancelDictation: () => call<void>("cancel_dictation"),
  detachSession: (id: string, sinkId: number) => call<void>("detach_session", { id, sinkId }),
  writeSession: (id: string, data: string) => call<void>("write_session", { id, data }),
  resizeSession: (id: string, cols: number, rows: number) => call<void>("resize_session", { id, cols, rows }),
  closeSession: (id: string) => call<void>("close_session", { id }),
  reconnectSession: (id: string, cols: number, rows: number) =>
    call<SessionInfo>("reconnect_session", { id, cols, rows }),
  restoreRemoteSessions: () => call<number>("restore_remote_sessions"),
  dismissAttention: (id: string) => call<void>("dismiss_attention", { id }),
  restoreAgentSessions: () => call<{ started: number; failed: string[] }>("restore_agent_sessions"),

  isolationSettings: () => call<IsolationSettings>("isolation_settings"),
  saveIsolationSettings: (settings: IsolationSettings) => call<void>("save_isolation_settings", { settings }),
  isolationDoctor: (isolation: Isolation, projectId: string | null) =>
    call<Check[]>("isolation_doctor", { isolation, projectId }),
  isolationFix: (isolation: Isolation, fix: Fix, projectId: string | null) =>
    call<void>("isolation_fix", { isolation, fix, projectId }),
  openerSettings: () => call<OpenerSettings>("opener_settings"),
  saveOpenerSettings: (settings: OpenerSettings) => call<void>("save_opener_settings", { settings }),
  openerAppFromPath: (path: string) => call<OpenerApp>("opener_app_from_path", { path }),
  openInApp: (app: string, target: string, file?: string | null) =>
    call<void>("open_in_app", { app, target, file }),
  appIcon: (app: string) => call<string | null>("app_icon", { app }),
  removeIsolation: (isolation: Isolation) => call<void>("isolation_remove", { isolation }),
  agentStatuses: (isolation: Isolation) => call<AgentStatus[]>("agent_statuses", { isolation }),
  shareAgent: (isolation: Isolation, executable: string) => call<string>("share_agent", { isolation, executable }),
  runSnippet: (projectId: string, worktreePath: string, runId: string, command: string, onOutput: (line: LogLine) => void) => {
    const channel = new Channel<LogLine>();
    channel.onmessage = onOutput;
    return call<number | null>("run_snippet", { projectId, worktreePath, runId, command, onOutput: channel });
  },
  stopSnippet: (runId: string) => call<void>("stop_snippet", { runId }),
  /** Signs agents in `isolation` in with a new token; sessions using it show `name`. */
  signInAgent: (isolation: Isolation, executable: string, name: string, onLog: (line: LogLine) => void) => {
    const channel = new Channel<LogLine>();
    channel.onmessage = onLog;
    return call<void>("sign_in_agent", { isolation, executable, name, onLog: channel });
  },
  worktreeIsolation: (projectId: string, worktreePath: string) =>
    call<{ choice: ProjectIsolation; effective: Isolation }>("worktree_isolation", { projectId, worktreePath }),
  setWorktreeIsolation: (projectId: string, worktreePath: string, choice: ProjectIsolation) =>
    call<Isolation>("set_worktree_isolation", { projectId, worktreePath, choice }),
  buildIsolationImage: (isolation: Isolation, onLog: (line: LogLine) => void) => {
    const channel = new Channel<LogLine>();
    channel.onmessage = onLog;
    return call<void>("isolation_build_image", { isolation, onLog: channel });
  },
  /** A new account of `agent` to sign in next; the first one becomes its default. */
  addAccount: (agent: AccountAgent) => call<AgentAccount>("add_account", { agent }),
  setDefaultAccount: (id: string) => call<void>("set_default_account", { id }),
  /** Returns warnings about environments that couldn't be cleaned up. */
  removeAccount: (id: string) => call<string | null>("remove_account", { id }),
  /** Signs the account in with its agent's own sign-in in a throwaway container, as sign-in `<id>`;
   * resolves once it's signed in. */
  logInAccount: (id: string, onEvent: (event: LoginEvent) => void) => {
    const channel = new Channel<LoginEvent>();
    channel.onmessage = onEvent;
    return call<AgentAccount>("log_in_account", { id, onEvent: channel });
  },
  obtainAccountToken: (id: string, onEvent: (event: LoginEvent) => void) => {
    const channel = new Channel<LoginEvent>();
    channel.onmessage = onEvent;
    return call<void>("obtain_account_token", { id, onEvent: channel });
  },
  enterLoginCode: (id: string, code: string) => call<void>("enter_login_code", { id, code }),
  cancelLogin: (id: string) => call<void>("cancel_login", { id }),
  /** Each worktree's container or sandbox switches at its next session start while nothing runs in it. */
  /** `useDefault`, else `accountId` (`null`: none). */
  setProjectAccount: (projectId: string, agent: AccountAgent, useDefault: boolean, accountId: string | null) =>
    call<void>("set_project_account", { projectId, agent, useDefault, accountId }),
  setProjectSignIn: (projectId: string, signIn: AccountSignIn) =>
    call<void>("set_project_sign_in", { projectId, signIn }),
  projectAgentDir: (projectId: string, agent: AccountAgent) =>
    call<string>("project_agent_dir", { projectId, agent }),
  projectEnvironment: (projectId: string) => call<ProjectEnvironment>("project_environment", { projectId }),
  setProjectEnvironment: (projectId: string, environment: ProjectEnvironment) =>
    call<void>("set_project_environment", { projectId, environment }),
  projectSharedDir: (projectId: string) => call<string>("project_shared_dir", { projectId }),
  accountTokenSet: (accountId: string) => call<boolean>("account_token_set", { accountId }),
  setAccountToken: (accountId: string, token: string | null) =>
    call<void>("set_account_token", { accountId, token }),
  secretStatus: (scope: string, names: string[]) => call<[string, boolean][]>("secret_status", { scope, names }),
  setSecret: (scope: string, name: string, value: string) => call<void>("set_secret", { scope, name, value }),
  deleteSecret: (scope: string, name: string) => call<void>("delete_secret", { scope, name }),
  setVariable: (scope: string, name: string, value: string) => call<void>("set_variable", { scope, name, value }),
  deleteVariable: (scope: string, name: string) => call<void>("delete_variable", { scope, name }),
};

export const isRemoteBranch = (ref: string) => ref.startsWith("origin/");

/** A branch as GitHub names it, without the remote. */
export const branchName = (ref: string) => ref.replace(/^origin\//, "");

/** The project's default branch on the remote, which new worktrees start from and target. */
export const remoteDefaultBase = (project: Project) => `origin/${branchName(project.defaultBase)}`;

export const isGit = (project: Project) => project.kind !== "folder";

export const FOLDER_ADDED = "Added as a folder without git: agents work in the folder itself, with no worktrees, changes or pull requests.";

export function worktreeLabel(wt: Worktree): string {
  if (wt.branch) return wt.branch;
  return wt.head ? `detached @ ${wt.head.slice(0, 7)}` : (wt.path.split("/").pop() ?? wt.path);
}

export function errorMessage(e: unknown): string {
  return typeof e === "string" ? e : e instanceof Error ? e.message : JSON.stringify(e);
}
