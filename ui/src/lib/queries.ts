import { type QueryClient, type UseQueryResult, useMutation, useMutationState, useQueries, useQuery, useQueryClient } from "@tanstack/react-query";
import { open } from "./native";
import { useCallback, useState } from "react";

import {
  type AgentOptions,
  api,
  canChat,
  errorMessage,
  FOLDER_ADDED,
  type Isolation,
  type IsolationSettings,
  isGit,
  type JobOverview,
  type JobRun,
  type JobSpec,
  liveRuns,
  type LiveChat,
  type Project,
  type ProjectEnvironment,
  type Remote,
  type SessionInfo,
  withLiveRuns,
} from "./api";
import { useUi } from "./store";
import { toast } from "./toast";
import { offers } from "./transport";

export const keys = {
  projects: ["projects"] as const,
  keepAwake: ["keepAwake"] as const,
  push: ["push"] as const,
  browserAccess: ["browserAccess"] as const,
  browserRemote: ["browserRemote"] as const,
  chatImage: (sessionId: string, image: number) => ["chatImage", sessionId, image] as const,
  chatImageFile: (sessionId: string, message: string, path: string) => ["chatImageFile", sessionId, message, path] as const,
  activities: ["activities"] as const,
  worktrees: (projectId: string) => ["worktrees", projectId] as const,
  status: (path: string) => ["status", path] as const,
  diff: (worktreePath: string, file: string, base: string | null) => ["diff", worktreePath, file, base] as const,
  branchChanges: (worktreePath: string, base: string) => ["branchChanges", worktreePath, base] as const,
  worktreeIsolation: (path: string) => ["worktreeIsolation", path] as const,
  branches: (projectId: string) => ["branches", projectId] as const,
  setupScripts: (projectId: string) => ["setupScripts", projectId] as const,
  sessions: ["sessions"] as const,
  agentSettings: ["agentSettings"] as const,
  agentOptions: (profileId: string) => ["agentOptions", profileId] as const,
  accountToken: (accountId: string) => ["accountToken", accountId] as const,
  projectEnvironment: (projectId: string) => ["projectEnvironment", projectId] as const,
  isolationSettings: ["isolationSettings"] as const,
  allDoctor: ["doctor"] as const,
  doctor: (isolation: Isolation, projectId: string | null) => ["doctor", isolation, projectId] as const,
  agentStatuses: (isolation: Isolation) => ["agentStatuses", isolation] as const,
  allSecretStatus: ["secretStatus"] as const,
  secretStatus: (scope: string, names: string[]) => ["secretStatus", scope, names] as const,
  sshPasswordSet: (remote: Pick<Remote, "host" | "user" | "port"> | null) =>
    ["sshPassword", remote && { host: remote.host, user: remote.user, port: remote.port }] as const,
  sshHosts: ["sshHosts"] as const,
  branchLog: (path: string, base: string) => ["branchLog", path, base] as const,
  pullRequest: (path: string) => ["pullRequest", path] as const,
  openPullRequests: (projectId: string, onlyRequested: boolean) =>
    ["openPullRequests", projectId, onlyRequested] as const,
  environmentTemplates: (kind: string) => ["environmentTemplates", kind] as const,
  snapshots: ["environmentTemplates", "snapshots"] as const,
  snapshotCleanup: ["snapshotCleanup"] as const,
  openers: ["openers"] as const,
  appIcon: (app: string) => ["appIcon", app] as const,
  jobs: ["jobs"] as const,
  experts: ["experts"] as const,
  workflows: ["workflows"] as const,
  workflowRuns: ["workflowRuns"] as const,
  expertText: (id: string) => ["expertText", id] as const,
  jobRuns: (jobId: string) => ["jobs", jobId, "runs"] as const,
};

const liveChats = (all: SessionInfo[]): LiveChat[] =>
  all
    .filter((s) => s.state.kind === "running" && s.activity !== "idle")
    .map(({ id, activity, attention }) => ({ id, activity, attention }));

/** Only changes when a session starts or stops working or waiting, so job lists don't render on every session event. */
const useLiveChats = () =>
  useQuery({ queryKey: keys.sessions, queryFn: api.listSessions, select: liveChats }).data ?? NO_CHATS;
const NO_CHATS: LiveChat[] = [];

/** What an agent offers: from its last chat, else asked from the agent itself. The efforts are those of `model`, or all when it isn't listed. */
export function useAgentOptions(profileId: string, model: string) {
  const options = useUi((s) => s.agentOptions[profileId]);
  const { isFetching: loading } = useQuery({
    ...agentOptionsQuery(profileId),
    enabled: !options && !!profileId,
    refetchOnWindowFocus: false,
    refetchOnReconnect: false,
  });
  const models = namedModels(options);
  const efforts = models.find((m) => m.value === model)?.effortLevels ?? [...new Set(models.flatMap((m) => m.effortLevels))];
  return { models, efforts, permissionModes: options?.permissionModes ?? [], loading };
}

const agentOptionsQuery = (profileId: string) => ({
  queryKey: keys.agentOptions(profileId),
  queryFn: async () => {
    const asked = await api.agentOptions(profileId);
    useUi.getState().rememberAgentOptions(profileId, asked);
    return asked;
  },
  retry: false,
});

const namedModels = (options: AgentOptions | null | undefined) => options?.models.filter((m) => m.value !== "default") ?? [];

export function useModelList() {
  const qc = useQueryClient();
  const { data: settings } = useAgentSettings();
  const optionsOf = async (id: string) => {
    const query = agentOptionsQuery(id);
    // Asking starts the agent and can take 30 s, so one that just failed isn't asked again.
    if (qc.getQueryState(query.queryKey)?.status === "error") return null;
    return useUi.getState().agentOptions[id] ?? (await qc.fetchQuery(query).catch(() => null));
  };
  return async () => {
    const lines = (settings?.profiles ?? []).filter(canChat).map(async ({ id }) => {
      const models = namedModels(await optionsOf(id)).map((m) =>
        m.effortLevels.length ? `${m.value} (effort: ${m.effortLevels.join(", ")})` : m.value,
      );
      return `- ${id}: ${models.join("; ") || "unknown; use this agent only if the user asks for it"}`;
    });
    return (await Promise.all(lines)).join("\n");
  };
}

export const useExperts = () => useQuery({ queryKey: keys.experts, queryFn: api.listExperts });
export const useWorkflows = () => useQuery({ queryKey: keys.workflows, queryFn: api.listWorkflows });
export const useWorkflowRuns = () => useQuery({ queryKey: keys.workflowRuns, queryFn: api.listWorkflowRuns });
export const useJobWorkflowRun = (jobRunId: string | null) =>
  useQuery({
    queryKey: [...keys.workflowRuns, "job", jobRunId],
    queryFn: () => api.jobWorkflowRun(jobRunId!),
    enabled: !!jobRunId,
  });

export function useJobs() {
  const chats = useLiveChats();
  const select = useCallback((jobs: JobOverview[]) => withLiveRuns(jobs, chats), [chats]);
  return useQuery({ queryKey: keys.jobs, queryFn: api.listJobs, select });
}

/** The runs of several jobs, newest first: all that worki keeps once `enabled`, else none. */
export function useAllRunsOf(jobIds: string[], enabled: boolean) {
  const chats = useLiveChats();
  const combine = useCallback(
    (results: UseQueryResult<JobRun[]>[]) =>
      results.every((r) => r.data)
        ? liveRuns(results.flatMap((r) => r.data ?? []), chats).sort((a, b) => b.startedAt - a.startedAt)
        : undefined,
    [chats],
  );
  return useQueries({
    queries: jobIds.map((id) => ({ queryKey: keys.jobRuns(id), queryFn: () => api.jobRuns(id), enabled })),
    combine,
  });
}

export const useOpenerSettings = () =>
  useQuery({ queryKey: keys.openers, queryFn: api.openerSettings, enabled: offers("open_in_app") });

export function useSetProjectOpener(projectId: string) {
  const qc = useQueryClient();
  const { data: settings } = useOpenerSettings();
  return useMutation({
    mutationFn: async (appId: string | null) => {
      if (!settings) throw new Error("The settings haven't loaded yet.");
      const { [projectId]: _, ...projectDefaults } = settings.projectDefaults;
      await api.saveOpenerSettings({ ...settings, projectDefaults: appId ? { ...projectDefaults, [projectId]: appId } : projectDefaults });
    },
    onError: (e) => toast(`Couldn't save the app: ${errorMessage(e)}`),
    onSettled: () => qc.invalidateQueries({ queryKey: keys.openers }),
  });
}

export const useAppIcon = (app: string) =>
  useQuery({ queryKey: keys.appIcon(app), queryFn: () => api.appIcon(app), staleTime: Infinity });

/** `origin/<base>` when it exists, else `base`: what the worktree is compared with. */
export const useCompareBase = (worktreePath: string, base: string | null) =>
  useQuery({
    queryKey: ["compareBase", worktreePath, base],
    queryFn: () => api.compareBase(worktreePath, base!),
    enabled: !!base,
    staleTime: 60_000,
  }).data ?? base;

export const useBranchLog = (worktreePath: string, base: string | null) =>
  useQuery({
    queryKey: keys.branchLog(worktreePath, base ?? ""),
    queryFn: () => api.branchLog(worktreePath, base),
    refetchInterval: 10_000,
  });

export const usePullRequest = (worktreePath: string, enabled: boolean) =>
  useQuery({
    queryKey: keys.pullRequest(worktreePath),
    queryFn: () => api.pullRequest(worktreePath),
    enabled,
    refetchInterval: 60_000,
    retry: false,
  });

export const useOpenPullRequests = (projectId: string, onlyRequested: boolean, enabled: boolean) =>
  useQuery({
    queryKey: keys.openPullRequests(projectId, onlyRequested),
    queryFn: () => api.openPullRequests(projectId, onlyRequested),
    enabled,
    refetchInterval: 120_000,
    retry: false,
  });

export const useEnvironmentTemplates = (isolation: Isolation) =>
  useQuery({
    queryKey: keys.environmentTemplates(isolation.kind),
    queryFn: () => api.environmentTemplates(isolation),
    staleTime: 30_000,
  });

export const useSnapshots = () => useQuery({ queryKey: keys.snapshots, queryFn: api.snapshots });

export const useSnapshotCleanup = () => useQuery({ queryKey: keys.snapshotCleanup, queryFn: api.snapshotCleanup });

export const useIsolationSettings = () =>
  useQuery({ queryKey: keys.isolationSettings, queryFn: api.isolationSettings });

export function useUpdateIsolationSettings() {
  const qc = useQueryClient();
  const { data: settings } = useIsolationSettings();
  return useMutation({
    mutationFn: async (change: Partial<IsolationSettings>) => {
      if (!settings) throw new Error("The settings haven't loaded yet.");
      await api.saveIsolationSettings({ ...settings, ...change });
    },
    onSettled: () => qc.invalidateQueries({ queryKey: keys.isolationSettings }),
  });
}

export const useDoctor = (isolation: Isolation | null, projectId: string | null) =>
  useQuery({
    queryKey: keys.doctor(isolation ?? { kind: "none" }, projectId),
    queryFn: () => api.isolationDoctor(isolation!, projectId),
    enabled: !!isolation && isolation.kind !== "none",
    staleTime: 0,
  });

/** The isolation a project's worktrees inherit; undefined while it depends on unloaded global settings. */
export function useProjectDefaultIsolation(project: Project): Isolation | undefined {
  const { data: settings } = useIsolationSettings();
  return project.isolation.kind === "inherit" ? settings?.default : project.isolation;
}

/** Refreshes everything that shows which secrets are stored, after one was saved or removed. */
export function useRefreshSecrets() {
  const qc = useQueryClient();
  return async () => {
    await qc.invalidateQueries({ queryKey: keys.agentSettings });
    qc.invalidateQueries({ queryKey: keys.allSecretStatus });
  };
}

export const useAgentStatuses = (isolation: Isolation) =>
  useQuery({ queryKey: keys.agentStatuses(isolation), queryFn: () => api.agentStatuses(isolation), staleTime: 0 });

export const useSshHosts = () => useQuery({ queryKey: keys.sshHosts, queryFn: api.sshHosts });

export const useSshPasswordSet = (remote: Pick<Remote, "host" | "user" | "port"> | null) =>
  useQuery({
    queryKey: keys.sshPasswordSet(remote),
    queryFn: () => api.sshPasswordSet(remote!),
    enabled: !!remote,
  });

export const useSecretStatus = (scope: string, names: string[]) =>
  useQuery({ queryKey: keys.secretStatus(scope, names), queryFn: () => api.secretStatus(scope, names) });

const tabSessions = (all: SessionInfo[]) => all.filter((s) => !s.panel);

/** Sessions shown as tabs; the shells of the terminal panels are left out. */
export const useSessions = () => useQuery({ queryKey: keys.sessions, queryFn: api.listSessions, select: tabSessions });

export const worktreeShells = (all: SessionInfo[], worktreePath: string) =>
  all.filter((s) => s.panel && s.worktreePath === worktreePath).sort((a, b) => a.createdAt - b.createdAt);

/** The shell in a worktree's terminal panel, once it was started. */
export const useWorktreeShells = (worktreePath: string) =>
  useQuery({ queryKey: keys.sessions, queryFn: api.listSessions, select: (all) => worktreeShells(all, worktreePath) });

export const rememberSession = (qc: QueryClient, info: SessionInfo) =>
  qc.setQueryData<SessionInfo[]>(keys.sessions, (old = []) =>
    old.some((s) => s.id === info.id) ? old : [...old, info],
  );

export const useAgentSettings = () => useQuery({ queryKey: keys.agentSettings, queryFn: api.agentSettings });

export function useAgentCommand(profileId: string | null): string | undefined {
  const { data } = useQuery({
    queryKey: keys.agentSettings,
    queryFn: api.agentSettings,
    select: (s) => s.profiles.find((p) => p.id === profileId)?.command,
  });
  return data;
}

/** Looks up an agent profile's name; an unknown id shows as itself. */
export function useAgentNameOf() {
  const { data } = useAgentSettings();
  return (profileId: string) => data?.profiles.find((p) => p.id === profileId)?.name ?? profileId;
}

/** What a job runs, for lists: its agent and settings, or its workflow; `text` describes it. */
export function useJobTarget(job: JobSpec) {
  const agentName = useAgentNameOf();
  const { data: workflows } = useWorkflows();
  if (!job.workflow) {
    const settings = [job.model ?? "default", job.effort].filter(Boolean).join(" · ");
    const name = agentName(job.profileId);
    return { label: "Agent", name, line: `${name} · ${settings}`, text: job.prompt };
  }
  const name = workflows?.find((w) => w.id === job.workflow)?.name ?? "Removed workflow";
  return { label: "Workflow", name, line: name, text: `Runs the workflow ${name}.` };
}

/** Runs a change to the agent settings, showing it busy and its error, then reloads them. */
export function useSaveAgentSettings() {
  const qc = useQueryClient();
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState<string | null>(null);
  async function save(change: () => Promise<unknown>) {
    setBusy(true);
    setError(null);
    try {
      await change();
    } catch (e) {
      setError(errorMessage(e));
    } finally {
      setBusy(false);
      await qc.invalidateQueries({ queryKey: keys.agentSettings });
    }
  }
  return { busy, error, save };
}

export const useProjects = () => useQuery({ queryKey: keys.projects, queryFn: api.listProjects });

export const useWorktrees = (projectId: string) =>
  useQuery({
    queryKey: keys.worktrees(projectId),
    queryFn: () => api.listWorktrees(projectId),
    enabled: !!projectId,
    refetchInterval: 15_000,
  });

export const useWorktreeStatus = (path: string | null, refetchInterval = 15_000) =>
  useQuery({
    queryKey: keys.status(path ?? ""),
    queryFn: () => api.worktreeStatus(path!),
    enabled: !!path,
    refetchInterval,
  });

export const useFileDiff = (worktreePath: string, file: string, base: string | null) =>
  useQuery({
    queryKey: keys.diff(worktreePath, file, base),
    queryFn: () => api.fileDiff(worktreePath, file, base),
    refetchInterval: 5_000,
  });

export const useBranchChanges = (worktreePath: string, base: string | null) =>
  useQuery({
    queryKey: keys.branchChanges(worktreePath, base ?? ""),
    queryFn: () => api.branchChanges(worktreePath, base!),
    enabled: !!base,
    refetchInterval: 5_000,
  });

export const useWorktreeIsolation = (projectId: string, worktreePath: string, enabled = true) =>
  useQuery({
    queryKey: keys.worktreeIsolation(worktreePath),
    queryFn: () => api.worktreeIsolation(projectId, worktreePath),
    enabled,
  });

export const useBranches = (projectId: string) =>
  useQuery({ queryKey: keys.branches(projectId), queryFn: () => api.listBranches(projectId) });

export const useSetupScripts = (projectId: string) =>
  useQuery({ queryKey: keys.setupScripts(projectId), queryFn: () => api.setupScripts(projectId) });

export function useOpenAddedProject() {
  const qc = useQueryClient();
  const select = useUi((s) => s.select);
  return async (project: Project) => {
    await qc.invalidateQueries({ queryKey: keys.projects });
    select(project.id, project.repoPath);
    if (!isGit(project)) toast(FOLDER_ADDED);
  };
}

export function useAddProject() {
  const openAdded = useOpenAddedProject();
  return useMutation({
    mutationFn: async () => {
      const path = await open({ directory: true, title: "Choose a git repository or a folder" });
      return path ? api.addProject(path) : null;
    },
    onSuccess: (project) => project && openAdded(project),
  });
}

const FETCHED_KINDS = [
  "branches",
  "compareBase",
  "branchLog",
  "branchChanges",
  "status",
  "pullRequest",
  "openPullRequests",
];

export function useFetchProject() {
  const qc = useQueryClient();
  return useMutation({
    mutationKey: ["fetchProject"],
    mutationFn: async (project: Project) => {
      await api.fetchRemote(project.repoPath);
      await qc.invalidateQueries({ predicate: ({ queryKey: [kind] }) => FETCHED_KINDS.includes(kind as string) });
    },
    onError: (e, project) => toast(`Couldn't fetch ${project.name}: ${errorMessage(e)}`),
  });
}

export function useFetchingProject(projectId: string): boolean {
  const pending = useMutationState({
    filters: { mutationKey: ["fetchProject"], status: "pending" },
    select: (m) => (m.state.variables as Project | undefined)?.id,
  });
  return pending.includes(projectId);
}

export function useReorderProjects() {
  const qc = useQueryClient();
  return useMutation({
    mutationFn: api.reorderProjects,
    onMutate: (ids: string[]) =>
      qc.setQueryData<Project[]>(keys.projects, (old) =>
        old && [...old].sort((a, b) => ids.indexOf(a.id) - ids.indexOf(b.id)),
      ),
    onError: (e) => {
      toast(`Couldn't save the project order: ${errorMessage(e)}`);
      qc.invalidateQueries({ queryKey: keys.projects });
    },
  });
}

export function useProjectEnvironment(projectId: string) {
  return useQuery({
    queryKey: keys.projectEnvironment(projectId),
    queryFn: () => api.projectEnvironment(projectId),
  });
}

/** Changes some of a project's environment settings and keeps the rest. */
export function useUpdateProjectEnvironment(projectId: string) {
  const qc = useQueryClient();
  const { data: environment } = useProjectEnvironment(projectId);
  return useMutation({
    mutationFn: async (change: Partial<ProjectEnvironment>) => {
      if (!environment) throw new Error("The project's settings haven't loaded yet.");
      await api.setProjectEnvironment(projectId, { ...environment, ...change });
    },
    onSettled: () => qc.invalidateQueries({ queryKey: keys.projectEnvironment(projectId) }),
  });
}
