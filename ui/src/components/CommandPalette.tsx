import { useQueries } from "@tanstack/react-query";
import clsx from "clsx";
import {
  AppWindow,
  Box,
  Camera,
  Folder,
  FolderGit2,
  FolderPlus,
  GitBranch,
  GitBranchPlus,
  GitCompareArrows,
  House,
  Moon,
  PanelBottom,
  RefreshCw,
  Search,
  Server,
  Settings,
  Settings2,
  SquareTerminal,
} from "lucide-react";
import { type ReactNode, useEffect, useMemo, useRef, useState } from "react";

import { kbd } from "../lib/platform";
import { api, canChat, defaultOpener, errorMessage, isGit, worktreeLabel } from "../lib/api";
import { runCommand } from "../lib/commands";
import { keys, useAddProject, useAgentSettings, useFetchProject, useOpenerSettings, useProjects } from "../lib/queries";
import { useAgentView, useUi } from "../lib/store";
import { toast } from "../lib/toast";
import { AgentIcon } from "./AgentIcon";
import { SETTINGS_PAGES } from "./SettingsView";
import { terminalPanelName } from "./TerminalPanel";
import { environmentShellLabel, useEffectiveIsolation } from "./WorktreeIsolation";
import { worktreeActions } from "./worktreeActions";

interface Item {
  id: string;
  label: string;
  detail?: string;
  icon: ReactNode;
  run: () => void;
}

export function CommandPalette({ onClose }: { onClose: () => void }) {
  const { data: projects = [] } = useProjects();
  const { data: agents } = useAgentSettings();
  const { data: openers } = useOpenerSettings();
  const worktreeLists = useQueries({
    queries: projects.map((p) => ({ queryKey: keys.worktrees(p.id), queryFn: () => api.listWorktrees(p.id) })),
  });
  const select = useUi((s) => s.select);
  const openDialog = useUi((s) => s.openDialog);
  const toggleChanges = useUi((s) => s.toggleChanges);
  const toggleTerminal = useUi((s) => s.toggleTerminal);
  const theme = useUi((s) => s.theme);
  const setTheme = useUi((s) => s.setTheme);
  const agentView = useAgentView();
  const selectedProjectId = useUi((s) => s.selectedProjectId);
  const selectedWorktree = useUi((s) => s.selectedWorktreePath);
  const { mutate: addRepository } = useAddProject();
  const { mutate: fetchRemote } = useFetchProject();
  const [query, setQuery] = useState("");
  const [cursor, setCursor] = useState(0);
  const list = useRef<HTMLDivElement>(null);

  const projectIndex = projects.findIndex((p) => p.id === selectedProjectId);
  const project = projects[projectIndex];
  const worktree = worktreeLists[projectIndex]?.data?.find((w) => w.path === selectedWorktree);
  const shellLabel = environmentShellLabel(useEffectiveIsolation(project, worktree));
  const opener = defaultOpener(openers, project?.id);

  const items = useMemo<Item[]>(() => {
    const out: Item[] = [];
    if (project && worktree) {
      const where = worktreeLabel(worktree);
      for (const p of agents?.profiles ?? []) {
        out.push({
          id: `agent:${p.id}`,
          label: `New ${p.name} ${canChat(p) && agentView === "chat" ? "chat" : "session"}`,
          detail: p.id === agents?.defaultProfile ? kbd("⌘T") : undefined,
          icon: <AgentIcon command={p.command} size={16} />,
          run: () => runCommand({ kind: "newSession", profileId: p.id }),
        });
      }
      out.push({
        id: "shell",
        label: `New ${shellLabel.charAt(0).toLowerCase()}${shellLabel.slice(1)}`,
        detail: kbd("⌘⇧T"),
        icon: <SquareTerminal size={14} />,
        run: () => runCommand({ kind: "newSession", profileId: null }),
      });
      if (!project || isGit(project)) {
        out.push({ id: "changes", label: "Toggle changes panel", detail: kbd("⌘J"), icon: <GitCompareArrows size={14} />, run: toggleChanges });
      }
      out.push({
        id: "terminal",
        label: `Toggle ${terminalPanelName(project)}`,
        detail: "⌃`",
        icon: <PanelBottom size={14} />,
        run: toggleTerminal,
      });
      if (opener) {
        out.push({
          id: "openIn",
          label: `Open ${where} in ${opener.name}`,
          icon: <AppWindow size={14} />,
          run: () => api.openInApp(opener.path, worktree.path).catch((e) => toast(`Couldn't open ${opener.name}: ${errorMessage(e)}`)),
        });
      }
      if (!project.remote) {
        out.push({
          id: "environment",
          label: `Change isolation of ${where}…`,
          icon: <Box size={14} />,
          run: () => openDialog({ kind: "worktreeEnvironment", projectId: project.id, path: worktree.path }),
        });
        out.push({
          id: "snapshot",
          label: `Save snapshot of ${where}…`,
          icon: <Camera size={14} />,
          run: () => openDialog({ kind: "saveEnvironment", projectId: project.id, path: worktree.path }),
        });
      }
      for (const action of worktreeActions(project, worktree, openDialog)) {
        out.push({
          id: `wtAction:${action.label}`,
          label: action.label,
          icon: action.icon,
          run: () => action.onSelect(),
        });
      }
    }
    if (project) {
      if (isGit(project)) {
        out.push({
          id: "newWorktree",
          label: `New worktree in ${project.name}…`,
          detail: kbd("⌘⇧N"),
          icon: <GitBranchPlus size={14} />,
          run: () => openDialog({ kind: "newWorktree", projectId: project.id }),
        });
        out.push({
          id: "fetch",
          label: `Fetch ${project.name} from remote`,
          icon: <RefreshCw size={14} />,
          run: () => fetchRemote(project),
        });
      }
      out.push({
        id: "projectSettings",
        label: `${project.name} settings…`,
        icon: <Settings2 size={14} />,
        run: () => openDialog({ kind: "projectSettings", projectId: project.id }),
      });
    }
    out.push({ id: "newProject", label: "New project…", icon: <FolderPlus size={14} />, run: () => openDialog({ kind: "newProject" }) });
    out.push({ id: "addLocal", label: "Add local repository or folder…", icon: <FolderGit2 size={14} />, run: () => addRepository() });
    out.push({
      id: "addRemote",
      label: "Add remote repository or folder (SSH)…",
      icon: <Server size={14} />,
      run: () => openDialog({ kind: "addRemoteProject" }),
    });
    out.push({
      id: "theme",
      label: theme === "dark" ? "Switch to light theme" : "Switch to dark theme",
      icon: <Moon size={14} />,
      run: () => setTheme(theme === "dark" ? "light" : "dark"),
    });
    for (const page of SETTINGS_PAGES) {
      out.push({
        id: `settings:${page.id}`,
        label: `Settings: ${page.label}`,
        detail: page.id === "general" ? kbd("⌘,") : undefined,
        icon: <Settings size={14} />,
        run: () => openDialog({ kind: "settings", tab: page.id }),
      });
    }
    projects.forEach((p, i) => {
      for (const w of worktreeLists[i]?.data ?? []) {
        out.push({
          id: `wt:${w.path}`,
          label: worktreeLabel(w),
          detail: p.name,
          icon: !isGit(p) ? <Folder size={14} /> : w.isMain ? <House size={14} /> : <GitBranch size={14} />,
          run: () => select(p.id, w.path),
        });
      }
    });
    return out;
  }, [
    agents,
    agentView,
    projects,
    project,
    worktree,
    worktreeLists,
    shellLabel,
    opener,
    theme,
    toggleChanges,
    toggleTerminal,
    openDialog,
    setTheme,
    select,
    addRepository,
    fetchRemote,
  ]);

  const shown = useMemo(() => {
    const words = query.toLowerCase().split(/\s+/).filter(Boolean);
    return items.filter((it) => {
      const text = `${it.label} ${it.detail ?? ""}`.toLowerCase();
      return words.every((w) => text.includes(w));
    });
  }, [items, query]);

  useEffect(() => setCursor(0), [query]);
  useEffect(() => {
    list.current?.querySelector(`[data-index="${cursor}"]`)?.scrollIntoView({ block: "nearest" });
  }, [cursor]);

  function choose(item: Item | undefined) {
    if (!item) return;
    onClose();
    item.run();
  }

  return (
    <div
      data-overlay
      className="fixed inset-0 z-50 flex justify-center bg-black/20 pt-[14vh]"
      onMouseDown={(e) => e.target === e.currentTarget && onClose()}
    >
      <div className="flex h-fit max-h-[60vh] w-[min(560px,90vw)] flex-col overflow-hidden rounded-xl border border-line bg-elevated shadow-2xl">
        <div className="flex items-center gap-2 border-b border-line px-3">
          <Search size={14} className="text-faint" />
          <input
            autoFocus
            value={query}
            onChange={(e) => setQuery(e.target.value)}
            placeholder="Jump to a worktree or run a command…"
            spellCheck={false}
            className="h-11 flex-1 bg-transparent text-[14px] outline-none placeholder:text-faint"
            onKeyDown={(e) => {
              if (e.key === "Escape") onClose();
              else if (e.key === "ArrowDown") {
                e.preventDefault();
                setCursor((c) => Math.min(shown.length - 1, c + 1));
              } else if (e.key === "ArrowUp") {
                e.preventDefault();
                setCursor((c) => Math.max(0, c - 1));
              } else if (e.key === "Enter") {
                e.preventDefault();
                choose(shown[cursor]);
              }
            }}
          />
        </div>
        <div ref={list} className="overflow-y-auto p-1">
          {shown.length === 0 && <p className="px-3 py-4 text-xs text-faint">Nothing matches.</p>}
          {shown.map((it, i) => (
            <button
              key={it.id}
              data-index={i}
              onMouseMove={() => setCursor(i)}
              onClick={() => choose(it)}
              className={clsx(
                "flex h-8 w-full items-center gap-2.5 rounded-md px-2.5 text-left text-[13px]",
                i === cursor ? "bg-selected text-fg" : "text-muted",
              )}
            >
              <span className="text-faint">{it.icon}</span>
              <span className="min-w-0 flex-1 truncate">{it.label}</span>
              {it.detail && <span className="shrink-0 text-[11px] text-faint">{it.detail}</span>}
            </button>
          ))}
        </div>
      </div>
    </div>
  );
}
