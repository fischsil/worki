import { useQueryClient } from "@tanstack/react-query";
import clsx from "clsx";
import { openUrl } from "../lib/native";
import { Bot, Copy, LoaderCircle, MessageSquare, Plus, RotateCcw, SquareTerminal, X } from "lucide-react";
import { type ReactNode, useCallback, useEffect, useState } from "react";

import {
  api,
  canChat,
  defaultProfileOf,
  errorMessage,
  type Project,
  type SessionInfo,
  type SessionKind,
  type Worktree,
} from "../lib/api";
import { kbd, modKey } from "../lib/platform";
import { lastStep, useWorktreeActivity } from "../lib/activities";
import { onCommand } from "../lib/commands";
import { useCopy } from "../lib/useCopy";
import { type PendingSignIn, useSignIns } from "../lib/signIns";
import { keys, rememberSession, useAgentSettings, useSessions } from "../lib/queries";
import { useNarrow } from "../lib/narrow";
import { useAgentView, useUi } from "../lib/store";
import { ActivityDot, sessionState, stateLabel } from "./ActivityDot";
import { AgentIcon } from "./AgentIcon";
import { AgentStatus } from "./AgentStatus";
import { ChatView } from "./ChatView";
import { TerminalView } from "./TerminalView";
import { Button, ErrorText, Hint, IconButton } from "./ui";
import { Dialog } from "./Dialog";
import { Menu } from "./Menu";
import { environmentShellLabel, useEffectiveIsolation } from "./WorktreeIsolation";

const INITIAL_COLS = 120;
const INITIAL_ROWS = 32;

const asKind = (kind: SessionKind) => (kind === "chat" ? "a chat" : "a terminal");

export function SessionArea({ project, worktree }: { project: Project; worktree: Worktree }) {
  const qc = useQueryClient();
  const { data: allSessions = [] } = useSessions();
  const { data: agents } = useAgentSettings();
  const activeId = useUi((s) => s.activeSession[worktree.path]);
  const setActive = useUi((s) => s.setActiveSession);
  const narrow = useNarrow();
  const agentView = useAgentView();
  const [error, setError] = useState<string | null>(null);
  const [pending, setPending] = useState<string | null>(null);
  const busy = useWorktreeActivity(worktree.path);
  const starting = pending && ((busy && lastStep(busy)) ?? pending);

  const sessions = allSessions.filter((s) => s.worktreePath === worktree.path);
  const active = sessions.find((s) => s.id === activeId) ?? sessions[sessions.length - 1];
  const profiles = agents?.profiles ?? [];
  const defaultProfile = defaultProfileOf(agents);
  const shellLabel = environmentShellLabel(useEffectiveIsolation(project, worktree));

  const spawn = useCallback(
    async (profileId: string | null, resumeId: string | null = null, kind?: SessionKind) => {
      setError(null);
      const profile = profiles.find((p) => p.id === profileId);
      const chat = !!profile && canChat(profile) && (kind ?? agentView) === "chat";
      setPending(resumeId ? "Resuming…" : `Starting ${profile?.name ?? "shell"}…`);
      try {
        const info = chat
          ? await api.spawnChatSession(project.id, worktree.path, profile.id, resumeId)
          : await api.spawnSession(project.id, worktree.path, profileId, INITIAL_COLS, INITIAL_ROWS, resumeId);
        rememberSession(qc, info);
        setActive(worktree.path, info.id);
      } catch {
        // The worktree's activity shows why the start failed.
      } finally {
        setPending(null);
      }
    },
    [project.id, worktree.path, qc, setActive, profiles, agentView],
  );

  const pendingStart = useUi((s) => s.pendingStart);
  const agentsLoaded = !!agents;
  useEffect(() => {
    const start = useUi.getState().pendingStart;
    if (!agentsLoaded || start?.worktreePath !== worktree.path) return;
    useUi.setState({ pendingStart: null });
    spawn(start.profileId);
  }, [pendingStart, agentsLoaded, worktree.path, spawn]);

  async function close(session: SessionInfo) {
    await api.closeSession(session.id).catch(() => {});
    qc.setQueryData<SessionInfo[]>(keys.sessions, (old = []) => old.filter((s) => s.id !== session.id));
  }

  const resumes = (session: SessionInfo) =>
    profiles.find((p) => p.id === session.profileId)?.command.trim().split(/\s+/)[0] === "claude";

  async function restart(session: SessionInfo) {
    await close(session);
    await spawn(session.profileId, resumes(session) ? session.id : null, session.kind);
  }

  async function reconnect(session: SessionInfo) {
    setError(null);
    try {
      const info = await api.reconnectSession(session.id, INITIAL_COLS, INITIAL_ROWS);
      qc.setQueryData<SessionInfo[]>(keys.sessions, (old = []) => old.map((s) => (s.id === info.id ? info : s)));
    } catch (e) {
      setError(errorMessage(e));
    }
  }

  const sessionIds = sessions.map((s) => s.id).join(",");
  useEffect(() => {
    const ids = sessionIds ? sessionIds.split(",") : [];
    const step = (by: number) => {
      if (ids.length === 0) return;
      const at = Math.max(0, ids.indexOf(active?.id ?? ""));
      setActive(worktree.path, ids[(at + by + ids.length) % ids.length]);
    };
    const offCommand = onCommand((c) => {
      if (c.kind === "newSession") spawn(c.profileId);
      else if (c.kind === "nextTab") step(c.step);
    });
    const onKey = (e: KeyboardEvent) => {
      if (!modKey(e)) return;
      if (e.key.toLowerCase() === "t") {
        e.preventDefault();
        spawn(e.shiftKey ? null : (defaultProfile?.id ?? null));
      } else if (e.shiftKey && (e.key === "[" || e.key === "{")) {
        e.preventDefault();
        step(-1);
      } else if (e.shiftKey && (e.key === "]" || e.key === "}")) {
        e.preventDefault();
        step(1);
      }
    };
    window.addEventListener("keydown", onKey);
    return () => {
      offCommand();
      window.removeEventListener("keydown", onKey);
    };
  }, [spawn, sessionIds, active?.id, defaultProfile?.id, setActive, worktree.path]);

  const otherKind = agentView === "chat" ? "terminal" : "chat";
  const newMenu = [
    ...profiles.map((p) => ({
      key: p.id,
      label: p.name,
      icon: <AgentIcon command={p.command} size={15} />,
      detail: p.id === defaultProfile?.id ? kbd("⌘T") : undefined,
      onSelect: ({ altKey }: { altKey: boolean }) => spawn(p.id, null, altKey ? otherKind : agentView),
    })),
    { key: "shell", label: shellLabel, icon: <SquareTerminal size={13} />, detail: kbd("⌘⇧T"), onSelect: () => spawn(null) },
  ];
  const menuNote = !narrow && profiles.some(canChat) && (
    <>
      Opens as {asKind(agentView)}; ⌥-click for {asKind(otherKind)}
    </>
  );

  const signIn = useSignIns((s) => s.byWorktree[worktree.path]);
  if (sessions.length === 0) {
    return (
      <div className="flex h-full flex-col items-center justify-center gap-4 p-8">
        {signIn && <SignInDialog signIn={signIn} />}
        <div className="flex size-12 items-center justify-center rounded-xl bg-hover">
          <Bot size={22} className="text-muted" />
        </div>
        <div className="w-full max-w-sm divide-y divide-line overflow-hidden rounded-lg border border-line">
          {[...(defaultProfile ? [defaultProfile] : []), ...profiles.filter((p) => p.id !== defaultProfile?.id)].map(
            (p) => {
              const kind: SessionKind = canChat(p) ? agentView : "terminal";
              return (
                <div key={p.id} className="flex items-center gap-2 px-3 py-2">
                  <AgentIcon command={p.command} size={16} className="shrink-0 text-muted" />
                  <span className="min-w-0 flex-1 truncate text-[13px]">{p.name}</span>
                  <Button
                    className="h-7 px-2.5 text-[12px]"
                    variant={p.id === defaultProfile?.id ? "primary" : "secondary"}
                    title={canChat(p) ? `⌥-click to open as ${asKind(otherKind)}` : undefined}
                    onClick={(e) => spawn(p.id, null, e.altKey ? otherKind : agentView)}
                  >
                    {kind === "chat" ? <MessageSquare size={12} /> : <SquareTerminal size={12} />}
                    Start
                  </Button>
                </div>
              );
            },
          )}
          <div className="flex items-center gap-2 px-3 py-2">
            <SquareTerminal size={14} className="shrink-0 text-muted" />
            <span className="min-w-0 flex-1 text-[13px]">{shellLabel}</span>
            <Button className="h-7 px-2.5 text-[12px]" onClick={() => spawn(null)}>
              <SquareTerminal size={12} />
              Start
            </Button>
          </div>
        </div>
        <p className="text-[11px] text-faint">
          {starting ?? (!narrow && (
            <>
              <Kbd>{kbd("⌘T")}</Kbd> starts {defaultProfile?.name ?? "an agent"}, <Kbd>{kbd("⌘⇧T")}</Kbd> a shell
            </>
          ))}
        </p>
      </div>
    );
  }

  return (
    <div className="flex h-full min-h-0 flex-col">
      {signIn && <SignInDialog signIn={signIn} />}
      <div className="flex h-12 shrink-0 items-center gap-1.5 border-b border-line px-2.5">
        <div className="flex min-w-0 flex-1 items-center gap-1.5 overflow-x-auto">
          {sessions.map((s) => (
            <SessionTab
              key={s.id}
              session={s}
              command={profiles.find((p) => p.id === s.profileId)?.command}
              selected={s.id === active?.id}
              onSelect={() => setActive(worktree.path, s.id)}
              onClose={() => close(s)}
            />
          ))}
          {starting && (
            <span className="flex h-9 shrink-0 items-center gap-2.5 rounded-md px-3.5 text-muted">
              <LoaderCircle size={12} className="animate-spin" />
              {starting}
            </span>
          )}
        </div>
        <Menu
          trigger={(toggle) => (
            <IconButton label="New session" onClick={toggle}>
              <Plus size={14} />
            </IconButton>
          )}
          items={newMenu}
          note={menuNote}
        />
      </div>
      {active?.state.kind === "running" && <AgentStatus session={active} />}
      {error && (
        <div className="px-3 pt-2">
          <ErrorText>{error}</ErrorText>
        </div>
      )}
      <div className="relative min-h-0 flex-1">
        {active &&
          (active.kind === "chat" ? (
            <ChatView key={`${active.id}-${active.createdAt}`} session={active} projectId={project.id} />
          ) : (
            <TerminalView key={`${active.id}-${active.createdAt}`} sessionId={active.id} active />
          ))}
        {active?.state.kind === "exited" &&
          (active.resumable && (active.kind === "chat" ? active.state.code === 255 : active.state.code !== 0) ? (
            <ExitBanner message={<>Connection to {active.runAs ?? "the host"} lost. The session keeps running there.</>}>
              <Button variant="primary" onClick={() => reconnect(active)}>
                <RotateCcw size={12} />
                Reconnect
              </Button>
              <Button variant="ghost" onClick={() => close(active)}>
                End session
              </Button>
            </ExitBanner>
          ) : (
            <ExitBanner
              message={
                <>
                  Process exited with code <span className="font-mono text-fg">{active.state.code}</span>
                </>
              }
            >
              <Button
                variant="primary"
                onClick={() => restart(active)}
                title={resumes(active) ? "Starts Claude again in this conversation" : undefined}
              >
                <RotateCcw size={12} />
                {resumes(active) ? "Continue conversation" : "Start again"}
              </Button>
              <Button variant="ghost" onClick={() => close(active)}>
                Close
              </Button>
            </ExitBanner>
          ))}
      </div>
    </div>
  );
}

function ExitBanner({ message, children }: { message: ReactNode; children: ReactNode }) {
  return (
    <div className="absolute inset-x-3 bottom-3 z-20 flex items-center gap-3 rounded-lg border border-line bg-elevated px-3 py-2 shadow-lg">
      <span className="flex-1 text-xs text-muted">{message}</span>
      {children}
    </div>
  );
}

function Kbd({ children }: { children: ReactNode }) {
  return <kbd className="rounded border border-line px-1 font-sans text-[10px] text-muted">{children}</kbd>;
}

function SessionTab({
  session,
  command,
  selected,
  onSelect,
  onClose,
}: {
  session: SessionInfo;
  command: string | undefined;
  selected: boolean;
  onSelect: () => void;
  onClose: () => void;
}) {
  const running = session.state.kind === "running";
  return (
    <div
      onClick={onSelect}
      onAuxClick={(e) => e.button === 1 && onClose()}
      className={clsx(
        "group flex h-9 shrink-0 items-center gap-2.5 rounded-md pr-2 pl-3.5 text-[14px]",
        selected ? "bg-selected text-fg" : "text-muted hover:bg-hover hover:text-fg",
      )}
    >
      <ActivityDot
        state={sessionState(session)}
        title={session.attention ? `Waiting: ${session.attention}` : stateLabel[sessionState(session)]}
      />
      {session.kind === "chat" && (
        <Hint title="Chat: worki draws the conversation" className="-mx-0.5 text-muted">
          <MessageSquare size={11} />
        </Hint>
      )}
      {command && <AgentIcon command={command} size={16} />}
      <span className={clsx("max-w-44 truncate", command && "max-md:hidden")}>{session.title}</span>
      {session.runAs && (
        <span className="rounded border border-line px-1 font-mono text-[10px] text-muted max-md:hidden" title={`Runs as ${session.runAs}`}>
          {session.runAs}
        </span>
      )}
      <button
        aria-label="Close session"
        title={running ? "Stop and close" : "Close"}
        onClick={(e) => {
          e.stopPropagation();
          onClose();
        }}
        className="flex size-4 items-center justify-center rounded opacity-0 group-hover:opacity-100 pointer-coarse:opacity-100 hover:bg-hover"
      >
        <X size={11} />
      </button>
    </div>
  );
}

/** An agent waits for its device-code sign-in in this worktree's environment. */
function SignInDialog({ signIn }: { signIn: PendingSignIn }) {
  const { copied, copy } = useCopy();
  return (
    <Dialog title={`Sign in to ${signIn.agent}`} onClose={() => api.cancelLogin(signIn.id)} width={440}>
      <p className="text-[13px] leading-relaxed text-muted">
        {signIn.agent} runs isolated in this worktree and isn't signed in there yet. It starts as soon as you've
        approved the sign-in.
      </p>
      <ol className="flex flex-col gap-3 text-[13px]">
        <li className="flex items-center gap-3">
          <span className="w-4 text-faint">1.</span>
          <Button variant="primary" onClick={() => openUrl(signIn.url)}>
            Open the sign-in page
          </Button>
        </li>
        <li className="flex items-center gap-3">
          <span className="w-4 text-faint">2.</span>
          <span>Enter</span>
          <code className="selectable rounded-md bg-hover px-2 py-1 font-mono text-[16px] tracking-widest">
            {signIn.code}
          </code>
          <Button onClick={() => copy(signIn.code)}>
            <Copy size={12} />
            {copied ? "Copied" : "Copy"}
          </Button>
        </li>
      </ol>
      <p className="text-xs text-faint">The code expires in 15 minutes. The sign-in stays in this worktree's environment.</p>
    </Dialog>
  );
}
