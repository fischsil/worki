import { platform } from "./platform";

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

export interface ProjectFiles {
  folder: string;
  worktrees: string[];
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

export function defaultOpener(settings: OpenerSettings | undefined, projectId?: string): OpenerApp | undefined {
  const find = (id: string | null | undefined) => settings?.apps.find((a) => a.id === id);
  return find(projectId && settings?.projectDefaults[projectId]) ?? find(settings?.defaultApp) ?? settings?.apps[0];
}

export interface OpenerSettings {
  apps: OpenerApp[];
  defaultApp: string | null;
  projectDefaults: Record<string, string>;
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

/** Who shares a set of files: all the project's worktrees, or each its own. */
export type FilesScope = "project" | "worktree";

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
