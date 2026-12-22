import { useQueryClient } from "@tanstack/react-query";
import { FolderGit2, GitBranchPlus } from "lucide-react";
import { type ReactNode, useEffect, useState } from "react";

import { NewProjectDialog } from "./components/NewProjectDialog";
import { AddRemoteProjectDialog } from "./components/AddRemoteProjectDialog";
import { CommandPalette } from "./components/CommandPalette";
import { JobDialog } from "./components/JobDialog";
import { JobsView } from "./components/JobsView";
import { ExpertsView } from "./components/ExpertsView";
import { RunWorkflowDialog } from "./components/RunWorkflowDialog";
import { WorkflowEditor } from "./components/WorkflowEditor";
import { WorkflowsView } from "./components/WorkflowsView";
import { MobileNewDialog } from "./components/MobileNewDialog";
import { MobileShell } from "./components/MobileShell";
import { NewWorktreeDialog } from "./components/NewWorktreeDialog";
import { ProjectSettingsDialog } from "./components/ProjectSettingsDialog";
import { QuittingOverlay } from "./components/QuittingOverlay";
import { RemoveWorktreeDialog } from "./components/RemoveWorktreeDialog";
import { SaveEnvironmentDialog } from "./components/SaveEnvironmentDialog";
import { SettingsView } from "./components/SettingsView";
import { Sidebar, StatusBar } from "./components/Sidebar";
import { Toaster } from "./components/Toaster";
import { Tooltips } from "./components/Tooltips";
import { Button } from "./components/ui";
import { WorktreeView } from "./components/WorktreeView";
import { WorktreeEnvironmentDialog } from "./components/WorktreeIsolation";
import { useActivityEvents } from "./lib/activities";
import { api, errorMessage, isGit, isolationLabel, type SessionInfo } from "./lib/api";
import { notify, useAttention } from "./lib/attention";
import { keys, useAddProject, useIsolationSettings, useProjects, useWorktrees } from "./lib/queries";
import { useNarrow } from "./lib/narrow";
import { useOpenFromNotification, useSyncPush } from "./lib/push";
import { useUi } from "./lib/store";
import { useApplyTheme } from "./lib/theme";
import { useAutoUpdates } from "./lib/updates";
import { UpdateDialog } from "./components/UpdateDialog";
import { useTauriEvent } from "./lib/events";
import { useFollowSignIns } from "./lib/signIns";
import { toast } from "./lib/toast";
import { kbd, modKey, platform } from "./lib/platform";

export function App() {
  const { data: projects = [], isFetched } = useProjects();
  const { selectedProjectId, selectedWorktreePath, select, dialog, openDialog, closeDialog, rounded, showJobs } = useUi();
  const page = useUi((s) => s.page);
  const project = projects.find((p) => p.id === selectedProjectId) ?? projects[0];
  const { data: worktrees = [] } = useWorktrees(project?.id ?? "");
  const worktree = worktrees.find((w) => w.path === selectedWorktreePath) ?? worktrees[0];
  const qc = useQueryClient();
  useApplyTheme();
  useAutoUpdates();
  const [palette, setPalette] = useState(false);
  const narrow = useNarrow();

  useTauriEvent("session-changed", (payload) => {
    if (qc.getQueryData<SessionInfo[]>(keys.sessions)?.some((s) => s.id === payload.id))
      qc.setQueryData<SessionInfo[]>(keys.sessions, (old) => old?.map((s) => (s.id === payload.id ? payload : s)));
    else qc.invalidateQueries({ queryKey: keys.sessions });
  });
  useTauriEvent("session-waiting", ({ title, body }) => notify(title, body));
  useAttention();
  useSyncPush();
  useOpenFromNotification();

  useFollowSignIns();
  useActivityEvents();
  useTauriEvent("data-changed", (changed) => {
    for (const data of changed) qc.invalidateQueries({ queryKey: [data] });
  });
  useTauriEvent("open-settings", () => openDialog({ kind: "settings", tab: "general" }));

  useTauriEvent("agent-installed", ({ projectId, worktreePath, agent }) =>
    toast(`${agent} was installed in this worktree's environment. Save a snapshot so new worktrees start with it.`, "info", {
      label: "Save snapshot…",
      run: () => openDialog({ kind: "saveEnvironment", projectId, path: worktreePath }),
    }),
  );

  const projectId = project?.id;
  const worktreePath = worktree?.path;
  useEffect(() => {
    if (projectId && worktreePath) api.warmWorktree(projectId, worktreePath).catch(() => {});
  }, [projectId, worktreePath]);

  useEffect(() => {
    const refresh = (n: number) => {
      if (n > 0) qc.invalidateQueries({ queryKey: keys.sessions });
    };
    api
      .restoreRemoteSessions()
      .then(refresh)
      .catch((e) => toast(`Couldn't reconnect remote sessions: ${errorMessage(e)}`));
    if (useUi.getState().reopenSessions)
      api
        .restoreAgentSessions()
        .then((report) => {
          refresh(report.started);
          for (const failure of report.failed) toast(`Couldn't reopen a session: ${failure}`);
        })
        .catch((e) => toast(`Couldn't reopen sessions: ${errorMessage(e)}`));
  }, [qc]);

  useEffect(() => {
    function onKey(e: KeyboardEvent) {
      if (modKey(e) && e.key === ",") {
        e.preventDefault();
        openDialog({ kind: "settings", tab: "general" });
        return;
      }
      if (modKey(e) && !e.shiftKey && e.key.toLowerCase() === "k") {
        e.preventDefault();
        setPalette((open) => !open);
        return;
      }
      if (e.ctrlKey && !e.metaKey && e.key === "`") {
        e.preventDefault();
        useUi.getState().toggleTerminal();
        return;
      }
      if (modKey(e) && !e.shiftKey && e.key.toLowerCase() === "j" && (!project || isGit(project))) {
        e.preventDefault();
        useUi.getState().toggleChanges();
        return;
      }
      if (!modKey(e) || !project) return;
      if (e.shiftKey && e.key.toLowerCase() === "n" && isGit(project)) {
        e.preventDefault();
        openDialog({ kind: "newWorktree", projectId: project.id });
      } else if (!e.shiftKey && /^[1-9]$/.test(e.key)) {
        const wt = worktrees[Number(e.key) - 1];
        if (wt) {
          e.preventDefault();
          select(project.id, wt.path);
        }
      }
    }
    window.addEventListener("keydown", onKey);
    return () => window.removeEventListener("keydown", onKey);
  }, [project, worktrees, openDialog, select]);

  const dialogProject = dialog && "projectId" in dialog ? projects.find((p) => p.id === dialog.projectId) : undefined;

  return (
    <div data-tauri-drag-region className="app-shell flex h-full flex-col">
      <QuittingOverlay />
      {narrow ? (
        <div className="min-h-0 flex-1">
          <MobileShell />
        </div>
      ) : (
        <div data-tauri-drag-region className="flex min-h-0 flex-1">
          <Sidebar />
          <main className="app-main min-w-0 flex-1 border-l border-line bg-panel">
            {showJobs ? (
              <JobsView />
            ) : page === "workflows" ? (
              <WorkflowsView />
            ) : page === "experts" ? (
              <ExpertsView />
            ) : page === "editor" ? (
              <WorkflowEditor />
            ) : project && worktree ? (
              <WorktreeView key={worktree.path} project={project} worktree={worktree} />
            ) : isFetched && projects.length === 0 ? (
              <Welcome />
            ) : project ? (
              <EmptyProject onCreate={() => openDialog({ kind: "newWorktree", projectId: project.id })} />
            ) : (
              <div data-tauri-drag-region className="h-full" />
            )}
          </main>
        </div>
      )}
      {rounded && !narrow && <StatusBar fullWidth />}

      {dialog?.kind === "newWorktree" &&
        dialogProject &&
        (narrow ? (
          <MobileNewDialog initial={dialogProject} onClose={closeDialog} />
        ) : (
          <NewWorktreeDialog project={dialogProject} onClose={closeDialog} />
        ))}
      {dialog?.kind === "settings" && <SettingsView tab={dialog.tab} />}
      {dialog?.kind === "projectSettings" && dialogProject && (
        <ProjectSettingsDialog project={dialogProject} onClose={closeDialog} />
      )}
      {dialog?.kind === "newProject" &&
        (narrow ? (
          <MobileNewDialog onClose={closeDialog} />
        ) : (
          <NewProjectDialog onClose={closeDialog} />
        ))}
      {dialog?.kind === "addRemoteProject" && <AddRemoteProjectDialog onClose={closeDialog} />}
      {dialog?.kind === "runWorkflow" && (
        <RunWorkflowDialog projectId={dialog.projectId} path={dialog.path} onClose={closeDialog} />
      )}
      {dialog?.kind === "job" && (
        <JobDialog jobId={dialog.jobId} projectId={dialog.projectId} onClose={closeDialog} />
      )}
      {palette && <CommandPalette onClose={() => setPalette(false)} />}
      {dialog?.kind === "update" && <UpdateDialog onClose={closeDialog} />}
      <Toaster />
      <Tooltips />
      {dialog?.kind === "saveEnvironment" && dialogProject && (
        <SaveEnvironmentDialog project={dialogProject} path={dialog.path} onClose={closeDialog} />
      )}
      {dialog?.kind === "worktreeEnvironment" && dialogProject && (
        <WorktreeEnvironmentDialog project={dialogProject} path={dialog.path} onClose={closeDialog} />
      )}
      {dialog?.kind === "removeWorktree" && dialogProject && (
        <RemoveWorktreeDialog project={dialogProject} path={dialog.path} onClose={closeDialog} />
      )}
    </div>
  );
}

function Welcome() {
  const addProject = useAddProject();
  const openDialog = useUi((s) => s.openDialog);
  const { data: isolation } = useIsolationSettings();
  const current = isolation?.default;
  return (
    <Centered>
      <FolderGit2 size={28} className="text-muted" />
      <h1 className="text-lg font-semibold">Welcome to worki</h1>
      <p className="max-w-sm text-center text-xs leading-relaxed text-muted">
        worki gives each agent its own git worktree, so several can work on one repository at the same time.
      </p>
      <ol className="flex w-[min(420px,90vw)] flex-col gap-2">
        <Step n={1} title="Choose where agents run">
          <span className="text-xs text-muted">
            Now: {current ? isolationLabel(current) : "…"}. Isolation keeps agents away from the rest of
            your {platform.host}.
          </span>
          <Button className="self-start" onClick={() => openDialog({ kind: "settings", tab: "isolation" })}>
            Choose isolation…
          </Button>
        </Step>
        <Step n={2} title="Add a repository or a folder, or start a new one">
          <div className="flex flex-wrap gap-2">
            <Button variant="primary" onClick={() => addProject.mutate()}>
              Add repository or folder…
            </Button>
            <Button onClick={() => openDialog({ kind: "newProject" })}>New…</Button>
            <Button onClick={() => openDialog({ kind: "addRemoteProject" })}>Add remote (SSH)…</Button>
          </div>
          {addProject.error && <p className="text-xs text-removed">{String(addProject.error)}</p>}
        </Step>
        <Step n={3} title="Create a worktree and start an agent">
          <span className="text-xs text-muted">
            <kbd>{kbd("⌘⇧N")}</kbd> creates a worktree, <kbd>{kbd("⌘T")}</kbd> starts your default agent in it, <kbd>{kbd("⌘K")}</kbd> finds
            everything else.
          </span>
        </Step>
      </ol>
    </Centered>
  );
}

function Step({ n, title, children }: { n: number; title: string; children: ReactNode }) {
  return (
    <li className="flex gap-3 rounded-lg border border-line p-3">
      <span className="flex size-5 shrink-0 items-center justify-center rounded-full bg-accent text-[11px] font-semibold text-accent-fg">
        {n}
      </span>
      <div className="flex min-w-0 flex-1 flex-col gap-2">
        <span className="text-[13px] font-medium">{title}</span>
        {children}
      </div>
    </li>
  );
}

function EmptyProject({ onCreate }: { onCreate: () => void }) {
  return (
    <Centered>
      <GitBranchPlus size={28} className="text-muted" />
      <p className="max-w-xs text-center text-xs leading-relaxed text-muted">
        Each worktree is a separate checkout on its own branch, where agents can work without getting in each
        other's way.
      </p>
      <Button variant="primary" onClick={onCreate}>
        New worktree
      </Button>
      <span className="text-[11px] text-faint">{kbd("⌘⇧N")}</span>
    </Centered>
  );
}

function Centered({ children }: { children: ReactNode }) {
  return (
    <div data-tauri-drag-region className="flex h-full flex-col items-center justify-center gap-3">
      {children}
    </div>
  );
}
