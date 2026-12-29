import { create } from "zustand";
import { persist } from "zustand/middleware";
import type { AgentOptions, SessionKind } from "./api";
import type { AskPrompt } from "./askPrompts";
import { useNarrow } from "./narrow";

export type DialogState =
  | { kind: "newWorktree"; projectId: string }
  | { kind: "removeWorktree"; projectId: string; path: string }
  | { kind: "saveEnvironment"; projectId: string; path: string }
  | { kind: "worktreeEnvironment"; projectId: string; path: string }
  | { kind: "projectSettings"; projectId: string }
  | { kind: "addRemoteProject" }
  | { kind: "newProject" }
  | { kind: "job"; jobId: string | null; projectId: string | null }
  | { kind: "runWorkflow"; projectId: string; path: string }
  | { kind: "settings"; tab: SettingsTab }
  | { kind: "update" }
  | null;

export type SettingsTab = "general" | "appearance" | "openIn" | "agents" | "isolation" | "snapshots" | "sshHosts" | "variables";

export interface PrDraft {
  title: string;
  body: string;
}

export type ChangesScope = "uncommitted" | "branch";

export type Page = "workflows" | "experts";

/** `editingWorkflow` while a new workflow is written; no id is empty. */
export const NEW_WORKFLOW = "";

export type MobileTab = "inbox" | "projects" | "jobs" | "workflows" | "settings";

export type MobilePane = "sessions" | "uncommitted" | "branch";

export type Theme = "system" | "light" | "dark";

export const FONT_SIZES = [11, 12, 13, 14, 15, 16, 18];

export type Panel = "sidebar" | "diff" | "changes" | "terminal" | "workflowYaml" | "stepInspector" | "jobList" | "libraryList";

export const PANEL_LIMITS: Record<Panel, { min: number; max: number; initial: number }> = {
  sidebar: { min: 180, max: 480, initial: 256 },
  diff: { min: 280, max: 1400, initial: 560 },
  changes: { min: 180, max: 600, initial: 280 },
  terminal: { min: 80, max: 1000, initial: 240 },
  workflowYaml: { min: 240, max: 1200, initial: 420 },
  stepInspector: { min: 240, max: 640, initial: 320 },
  jobList: { min: 320, max: 900, initial: 460 },
  libraryList: { min: 200, max: 520, initial: 288 },
};

interface UiState {
  selectedProjectId: string | null;
  selectedWorktreePath: string | null;
  collapsed: Record<string, boolean>;
  /** The projects that were open before the last "Collapse all". */
  openBeforeCollapse: string[];
  /** Last focused session per worktree path. */
  activeSession: Record<string, string>;
  /** The selected terminal panel tab per worktree path. */
  activeTerminal: Record<string, string>;
  /** Pull request title and description an agent wrote, per worktree path, until the PR is created. */
  prDrafts: Record<string, PrDraft>;
  /** Changed "Ask agent" prompts; missing ones use the defaults in askPrompts.ts. */
  askPrompts: Partial<Record<AskPrompt, string>>;
  /** Command that writes commit messages and pull requests in the background; empty uses
   * `DEFAULT_WRITER_COMMAND`. */
  writerCommand: string;
  /** The same for experts and workflows; empty uses a changed `writerCommand`, else `DEFAULT_DEFINITION_WRITER_COMMAND`. */
  definitionWriterCommand: string;
  showChanges: boolean;
  /** The terminal panel below the sessions, a shell in the worktree outside its isolation. */
  showTerminal: boolean;
  /** Whether the changes panel lists uncommitted changes or everything since the base branch. */
  changesScope: ChangesScope;
  panelWidths: Record<Panel, number>;
  theme: Theme;
  rounded: boolean;
  /** Where a browser's "Open in" reaches the backend: the host in this computer's SSH config. */
  sshHost: string;
  editor: "vscode" | "cursor";
  /** The permission mode last picked in a chat, per project and agent profile; new chats start in it. */
  permissionModes: Record<string, Record<string, string>>;
  terminalFontSize: number;
  panelFontSize: number;
  diffFontSize: number;
  chatFontSize: number;
  sidebarFontSize: number;
  /** Start the Claude sessions that were open at the last quit again when worki starts. */
  reopenSessions: boolean;
  /** How agents that can chat open by default: as a chat or in a terminal. */
  agentView: SessionKind;
  /** Look for new worki releases on start and every few hours. */
  autoUpdate: boolean;
  /** The release the user chose to skip: automatic checks don't offer it again. */
  skippedUpdate: string | null;
  /** Groups each project's worktrees by open pull request: the user's and the ones they review. */
  showPullRequests: boolean;
  /** Reviewing lists only pull requests whose review is requested from the user themself. */
  onlyRequestedReviews: boolean;
  /** The sidebar shows only projects whose agents use this account (`""`: those without one);
   *  `null` shows all. */
  accountFilter: string | null;
  /** The branch's commit list is open, not folded to its heading. */
  commitListOpen: boolean;
  dialog: DialogState;
  /** The main area shows the jobs table instead of the selected worktree. */
  showJobs: boolean;
  /** The job the jobs table opens, once. */
  focusedJob: string | null;
  /** The main area shows the workflows or experts, or edits a workflow, instead of the selected worktree. */
  page: Page | null;
  /** The workflow the editor shows; `null` makes a new one. */
  editingWorkflow: string | null;
  /** The phone layout's bottom tab (ADR 0022). */
  mobileTab: MobileTab;
  /** The phone layout shows the selected worktree on top of its tab; `select` opens it. */
  mobileWorktreeOpen: boolean;
  mobilePane: MobilePane;
  /** A session to start once its worktree's session area shows. */
  pendingStart: { worktreePath: string; profileId: string | null } | null;
  setMobileTab: (tab: MobileTab) => void;
  setMobilePane: (pane: MobilePane) => void;
  closeMobileWorktree: () => void;
  focusJob: (jobId: string | null) => void;
  agentOptions: Record<string, AgentOptions>;
  openJobs: (jobId?: string | null) => void;
  openPage: (page: Page) => void;
  editWorkflow: (id: string | null) => void;
  rememberAgentOptions: (profileId: string, options: AgentOptions) => void;
  select: (projectId: string, worktreePath: string | null) => void;
  toggleCollapsed: (projectId: string) => void;
  collapseAll: (projectIds: string[]) => void;
  undoCollapseAll: (projectIds: string[]) => void;
  setActiveSession: (worktreePath: string, sessionId: string) => void;
  setActiveTerminal: (worktreePath: string, sessionId: string) => void;
  setPrDraft: (worktreePath: string, draft: PrDraft | null) => void;
  setAskPrompt: (kind: AskPrompt, text: string | null) => void;
  setWriterCommand: (command: string) => void;
  setDefinitionWriterCommand: (command: string) => void;
  toggleChanges: () => void;
  toggleTerminal: () => void;
  setChangesScope: (scope: ChangesScope) => void;
  setPanelWidth: (panel: Panel, width: number) => void;
  setTheme: (theme: Theme) => void;
  setRounded: (rounded: boolean) => void;
  setSshHost: (sshHost: string) => void;
  setEditor: (editor: "vscode" | "cursor") => void;
  setPermissionMode: (projectId: string, profileId: string, mode: string) => void;
  setTerminalFontSize: (size: number) => void;
  setPanelFontSize: (size: number) => void;
  setDiffFontSize: (size: number) => void;
  setChatFontSize: (size: number) => void;
  setSidebarFontSize: (size: number) => void;
  setReopenSessions: (on: boolean) => void;
  setAgentView: (view: SessionKind) => void;
  setAutoUpdate: (on: boolean) => void;
  setShowPullRequests: (on: boolean) => void;
  setOnlyRequestedReviews: (on: boolean) => void;
  setAccountFilter: (accountFilter: string | null) => void;
  setCommitListOpen: (open: boolean) => void;
  openDialog: (dialog: DialogState) => void;
  closeDialog: () => void;
}

export const useUi = create<UiState>()(
  persist(
    (set) => ({
      selectedProjectId: null,
      selectedWorktreePath: null,
      collapsed: {},
      openBeforeCollapse: [],
      activeSession: {},
      activeTerminal: {},
      prDrafts: {},
      askPrompts: {},
      writerCommand: "",
      definitionWriterCommand: "",
      showChanges: true,
      showTerminal: true,
      changesScope: "uncommitted",
      panelWidths: Object.fromEntries(Object.entries(PANEL_LIMITS).map(([p, l]) => [p, l.initial])) as Record<Panel, number>,
      theme: "system",
      rounded: true,
      sshHost: "",
      editor: "vscode",
      permissionModes: {},
      terminalFontSize: 13,
      panelFontSize: 13,
      diffFontSize: 13,
      chatFontSize: 14,
      sidebarFontSize: 13,
      reopenSessions: true,
      agentView: "terminal",
      autoUpdate: true,
      skippedUpdate: null,
      showPullRequests: false,
      onlyRequestedReviews: false,
      accountFilter: null,
      commitListOpen: false,
      dialog: null,
      showJobs: false,
      focusedJob: null,
      page: null,
      editingWorkflow: null,
      mobileTab: "inbox",
      mobileWorktreeOpen: false,
      mobilePane: "sessions",
      pendingStart: null,
      setMobileTab: (mobileTab) => set({ mobileTab, mobileWorktreeOpen: false, focusedJob: null }),
      setMobilePane: (mobilePane) => set({ mobilePane }),
      closeMobileWorktree: () => set({ mobileWorktreeOpen: false }),
      agentOptions: {},
      openJobs: (jobId = null) => set({ showJobs: true, page: null, focusedJob: jobId }),
      openPage: (page) => set({ page, showJobs: false, editingWorkflow: null }),
      editWorkflow: (id) => set({ page: "workflows", showJobs: false, editingWorkflow: id ?? NEW_WORKFLOW }),
      focusJob: (focusedJob) => set({ focusedJob }),
      rememberAgentOptions: (profileId, options) =>
        set((s) => ({ agentOptions: { ...s.agentOptions, [profileId]: options } })),
      select: (selectedProjectId, selectedWorktreePath) =>
        set({ selectedProjectId, selectedWorktreePath, showJobs: false, page: null, mobileWorktreeOpen: true, mobilePane: "sessions" }),
      toggleCollapsed: (id) => set((s) => ({ collapsed: { ...s.collapsed, [id]: !s.collapsed[id] } })),
      collapseAll: (ids) =>
        set((s) => ({
          collapsed: { ...s.collapsed, ...Object.fromEntries(ids.map((id) => [id, true])) },
          openBeforeCollapse: ids.filter((id) => !s.collapsed[id]),
        })),
      undoCollapseAll: (ids) =>
        set((s) => {
          const before = ids.filter((id) => s.openBeforeCollapse.includes(id));
          const reopen = before.length > 0 ? before : ids;
          return { collapsed: { ...s.collapsed, ...Object.fromEntries(reopen.map((id) => [id, false])) } };
        }),
      setActiveSession: (path, id) => set((s) => ({ activeSession: { ...s.activeSession, [path]: id } })),
      setActiveTerminal: (path, id) => set((s) => ({ activeTerminal: { ...s.activeTerminal, [path]: id } })),
      setPrDraft: (path, draft) =>
        set((s) => {
          const { [path]: _, ...rest } = s.prDrafts;
          return { prDrafts: draft ? { ...rest, [path]: draft } : rest };
        }),
      setAskPrompt: (kind, text) =>
        set((s) => {
          const { [kind]: _, ...rest } = s.askPrompts;
          return { askPrompts: text === null ? rest : { ...rest, [kind]: text } };
        }),
      setWriterCommand: (writerCommand) => set({ writerCommand }),
      setDefinitionWriterCommand: (definitionWriterCommand) => set({ definitionWriterCommand }),
      toggleChanges: () => set((s) => ({ showChanges: !s.showChanges })),
      toggleTerminal: () => set((s) => ({ showTerminal: !s.showTerminal })),
      setChangesScope: (changesScope) => set({ changesScope }),
      setPanelWidth: (panel, width) => {
        const { min, max } = PANEL_LIMITS[panel];
        set((s) => ({ panelWidths: { ...s.panelWidths, [panel]: Math.round(Math.min(max, Math.max(min, width))) } }));
      },
      setTheme: (theme) => set({ theme }),
      setRounded: (rounded) => set({ rounded }),
      setSshHost: (sshHost) => set({ sshHost }),
      setEditor: (editor) => set({ editor }),
      setPermissionMode: (projectId, profileId, mode) =>
        set((s) => ({
          permissionModes: { ...s.permissionModes, [projectId]: { ...s.permissionModes[projectId], [profileId]: mode } },
        })),
      setTerminalFontSize: (terminalFontSize) => set({ terminalFontSize }),
      setPanelFontSize: (panelFontSize) => set({ panelFontSize }),
      setDiffFontSize: (diffFontSize) => set({ diffFontSize }),
      setChatFontSize: (chatFontSize) => set({ chatFontSize }),
      setSidebarFontSize: (sidebarFontSize) => set({ sidebarFontSize }),
      setReopenSessions: (reopenSessions) => set({ reopenSessions }),
      setAgentView: (agentView) => set({ agentView }),
      setAutoUpdate: (autoUpdate) => set({ autoUpdate }),
      setShowPullRequests: (showPullRequests) => set({ showPullRequests }),
      setOnlyRequestedReviews: (onlyRequestedReviews) => set({ onlyRequestedReviews }),
      setAccountFilter: (accountFilter) => set({ accountFilter }),
      setCommitListOpen: (commitListOpen) => set({ commitListOpen }),
      openDialog: (dialog) => set({ dialog }),
      closeDialog: () => set({ dialog: null }),
    }),
    {
      name: "worki-ui",
      partialize: ({
        selectedProjectId,
        selectedWorktreePath,
        collapsed,
        openBeforeCollapse,
        showChanges,
        showTerminal,
        changesScope,
        panelWidths,
        theme,
        rounded,
        sshHost,
        editor,
        permissionModes,
        terminalFontSize,
        panelFontSize,
        diffFontSize,
        chatFontSize,
        sidebarFontSize,
        reopenSessions,
        agentView,
        autoUpdate,
        skippedUpdate,
        showPullRequests,
        onlyRequestedReviews,
        accountFilter,
        commitListOpen,
        prDrafts,
        askPrompts,
        writerCommand,
        definitionWriterCommand,
        agentOptions,
        mobileTab,
        focusedJob,
        mobileWorktreeOpen,
        mobilePane,
      }) => ({
        selectedProjectId,
        selectedWorktreePath,
        collapsed,
        openBeforeCollapse,
        showChanges,
        showTerminal,
        changesScope,
        panelWidths,
        theme,
        rounded,
        sshHost,
        editor,
        permissionModes,
        terminalFontSize,
        panelFontSize,
        diffFontSize,
        chatFontSize,
        sidebarFontSize,
        reopenSessions,
        agentView,
        autoUpdate,
        skippedUpdate,
        showPullRequests,
        onlyRequestedReviews,
        accountFilter,
        commitListOpen,
        prDrafts,
        askPrompts,
        writerCommand,
        definitionWriterCommand,
        agentOptions,
        mobileTab,
        focusedJob,
        mobileWorktreeOpen,
        mobilePane,
      }),
      merge: (persisted, current) => {
        const saved = persisted as Partial<UiState>;
        return { ...current, ...saved, panelWidths: { ...current.panelWidths, ...saved.panelWidths } };
      },
    },
  ),
);

/** Shows a session: its worktree, with that session's tab in front. */
export function openSession(projectId: string, session: { id: string; worktreePath: string }) {
  const ui = useUi.getState();
  ui.setActiveSession(session.worktreePath, session.id);
  ui.select(projectId, session.worktreePath);
}

/** Shows a worktree and starts an agent there, or a shell without `profileId`. */
export function startSession(projectId: string, worktreePath: string, profileId: string | null) {
  useUi.setState({ pendingStart: { worktreePath, profileId } });
  useUi.getState().select(projectId, worktreePath);
}

/** How an agent that can chat opens. A phone always chats: its terminal is view-only. */
export function useAgentView(): SessionKind {
  const agentView = useUi((s) => s.agentView);
  return useNarrow() ? "chat" : agentView;
}
