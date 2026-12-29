import type { Job, JobOverview, JobRun, JobSchedule, JobSpec } from "./jobTypes";
import type { Expert, ExpertSpec, Workflow, WorkflowRun, WorkflowSpec } from "./workflowTypes";
import { call, Channel } from "./transport";
import { isContainer, projectIsolation } from "./projectTypes";
import type {
  AgentStatus,
  BaseUpdate,
  BranchChanges,
  Check,
  CommitInfo,
  CreatedWorktree,
  FailedCheck,
  Fix,
  Isolation,
  IsolationSettings,
  JsonObject,
  LogLine,
  LoginEvent,
  OpenPullRequest,
  OpenerApp,
  OpenerSettings,
  Operation,
  PrComment,
  Project,
  ProjectEnvironment,
  ProjectFiles,
  ProjectIsolation,
  ProjectPatch,
  PullRequest,
  Remote,
  SetupScripts,
  SshAddress,
  SshHost,
  Worktree,
  WorktreeStatus,
} from "./projectTypes";
import type {
  AgentOptions,
  ChatAttachment,
  ChatSetting,
  DictationEvent,
  PermissionAnswer,
  RemoteControlAgent,
  SessionInfo,
} from "./sessionTypes";

export * from "./jobTypes";
export * from "./workflowTypes";

export * from "./projectTypes";
export * from "./sessionTypes";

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
  hasAccounts: boolean;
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

export const defaultProfileOf = (agents: AgentSettings | undefined): AgentProfile | undefined =>
  agents?.profiles.find((p) => p.id === agents.defaultProfile) ?? agents?.profiles[0];

export const hasAccounts = (executable: string) => builtInOf(executable)?.hasAccounts ?? false;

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

const writerCommandFor = (model: string) =>
  `claude --model ${model} {fork} --no-session-persistence --tools "" --strict-mcp-config --disable-slash-commands -p {prompt}`;

export const DEFAULT_WRITER_COMMAND = writerCommandFor("haiku");
/** Experts and workflows need more thought than a commit message. */
export const DEFAULT_DEFINITION_WRITER_COMMAND = writerCommandFor("sonnet");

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
  createProject: (name: string) => call<Project>("create_project", { name }),
  /** Null for a project outside ~/worki. */
  projectFiles: (id: string) => call<ProjectFiles | null>("project_files", { id }),
  sshHosts: () => call<SshHost[]>("ssh_hosts"),
  saveSshHost: (host: SshHost, password: string | null) => call<SshHost>("save_ssh_host", { host, password }),
  deleteSshHost: (id: string) => call<void>("delete_ssh_host", { id }),
  sshPasswordSet: ({ host, user, port }: SshAddress) => call<boolean>("ssh_password_set", { host, user, port }),
  setSshPassword: ({ host, user, port }: SshAddress, password: string | null) =>
    call<void>("set_ssh_password", { host, user, port, password }),
  updateProject: (id: string, patch: ProjectPatch) => call<Project>("update_project", { id, patch }),
  /** Resolves to a warning when the isolation cleanup had to be skipped or files stayed. */
  removeProject: (id: string, deleteFiles: boolean) => call<string | null>("remove_project", { id, deleteFiles }),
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
  draftExpert: (worktreePath: string, instructions: string, request: string, current: string, writer: Writer) =>
    call<string>("draft_expert", { worktreePath, instructions, request, current, writer }),
  draftWorkflow: (worktreePath: string, instructions: string, request: string, current: WorkflowSpec | null, writer: Writer) =>
    call<WorkflowSpec>("draft_workflow", { worktreePath, instructions, request, current, writer }),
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
  /** The VAPID public key, base64url, for `pushManager.subscribe`. */
  pushKey: () => call<string>("push_key"),
  subscribePush: (subscription: PushSubscriptionJSON) => call<void>("subscribe_push", { subscription }),
  unsubscribePush: (endpoint: string) => call<void>("unsubscribe_push", { endpoint }),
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
  saveJob: (groupId: string | null, projectIds: string[], spec: JobSpec, enabled: boolean) =>
    call<Job[]>("save_job", { groupId, projectIds, spec, enabled }),
  deleteJob: (id: string) => call<void>("delete_job", { id }),
  setJobEnabled: (id: string, enabled: boolean) => call<Job>("set_job_enabled", { id, enabled }),
  runJobNow: (id: string) => call<JobRun>("run_job_now", { id }),
  dismissJobRun: (id: string) => call<void>("dismiss_job_run", { id }),
  nextJobRun: (schedule: JobSchedule) => call<number | null>("next_job_run", { schedule }),
  listExperts: () => call<Expert[]>("list_experts"),
  expertText: (id: string) => call<string>("expert_text", { id }),
  saveExpert: (id: string | null, spec: ExpertSpec) => call<Expert>("save_expert", { id, spec }),
  saveExpertText: (id: string | null, text: string) => call<Expert>("save_expert_text", { id, text }),
  deleteExpert: (id: string) => call<void>("delete_expert", { id }),
  listWorkflows: () => call<Workflow[]>("list_workflows"),
  saveWorkflow: (id: string | null, spec: WorkflowSpec) => call<Workflow>("save_workflow", { id, spec }),
  deleteWorkflow: (id: string) => call<void>("delete_workflow", { id }),
  workflowYaml: (spec: WorkflowSpec) => call<string>("workflow_yaml", { spec }),
  parseWorkflowYaml: (text: string) => call<WorkflowSpec>("parse_workflow_yaml", { text }),
  listWorkflowRuns: () => call<WorkflowRun[]>("list_workflow_runs"),
  jobWorkflowRun: (jobRunId: string) => call<WorkflowRun | null>("job_workflow_run", { jobRunId }),
  runWorkflow: (projectId: string, worktreePath: string, workflowId: string, input: string) =>
    call<WorkflowRun>("run_workflow", { projectId, worktreePath, workflowId, input }),
  approveWorkflowRun: (id: string) => call<WorkflowRun>("approve_workflow_run", { id }),
  stopWorkflowRun: (id: string) => call<WorkflowRun>("stop_workflow_run", { id }),
  dismissWorkflowRun: (id: string) => call<void>("dismiss_workflow_run", { id }),

  listSessions: () => call<SessionInfo[]>("list_sessions"),
  /** Starts an agent as a chat; `attachSession` then streams one `ChatEvent` as JSON per line. */
  spawnChatSession: (projectId: string, worktreePath: string, profileId: string, resumeId: string | null = null) =>
    call<SessionInfo>("spawn_chat_session", { projectId, worktreePath, profileId, resumeId }),
  /** An image sent in a chat session, as a data URL. */
  chatImage: (id: string, image: number) => call<string>("chat_image", { id, image }),
  chatImageFile: (worktreePath: string, path: string) => call<string>("chat_image_file", { worktreePath, path }),
  sendChatMessage: (id: string, text: string, attachments: ChatAttachment[] = []) =>
    call<void>("send_chat_message", { id, text, attachments }),
  agentOptions: (profileId: string) => call<AgentOptions>("agent_options", { profileId }),
  saveAttachment: (id: string, name: string, data: string) => call<string>("save_attachment", { id, name, data }),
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
