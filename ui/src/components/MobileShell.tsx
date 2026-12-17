import clsx from "clsx";
import { BellRing, CalendarClock, FolderGit2, Inbox as InboxIcon, Plus, Settings } from "lucide-react";
import { type ReactNode, useEffect } from "react";

import { isGit, type Project, projectOfWorktree, type SessionInfo } from "../lib/api";
import { useChat } from "../lib/chat";
import { needsUserCount } from "../lib/jobs";
import { useJobs, useProjects, useSessions, useWorktrees, useWorktreeStatus } from "../lib/queries";
import { quickAllowable } from "../lib/risk";
import { type MobileTab, useUi } from "../lib/store";
import { plural } from "../lib/text";
import { ActivityDot, sessionState, stateLabel } from "./ActivityDot";
import { type Permission, summary, useAnswer } from "./ChatView";
import { JobsView } from "./JobsView";
import { Sidebar } from "./Sidebar";
import { Button, DiffStat, ErrorText, ProjectLabel } from "./ui";
import { WorktreeView } from "./WorktreeView";

/** The phone layout (ADR 0022): one screen at a time, an inbox as home, the worktree on top. */
export function MobileShell() {
  const tab = useUi((s) => s.mobileTab);
  const open = useUi((s) => s.mobileWorktreeOpen);
  useEffect(() => useUi.getState().closeMobileWorktree(), []);
  useWorktreeHistory(open);

  return (
    <div className="flex h-full flex-col bg-sidebar">
      <div className="min-h-0 flex-1">
        {open ? <OpenWorktree /> : tab === "inbox" ? <Inbox /> : tab === "projects" ? <Sidebar fill /> : <JobsView />}
      </div>
      {!open && <TabBar tab={tab} />}
    </div>
  );
}

/** Puts an open worktree on the browser's history: Back, the back gesture and the header's Back
 *  button all pop it, and only the pop closes it. */
function useWorktreeHistory(open: boolean) {
  useEffect(() => {
    if (!open) return;
    history.pushState({ worktree: true }, "");
    const onPop = () => useUi.getState().closeMobileWorktree();
    window.addEventListener("popstate", onPop);
    return () => {
      window.removeEventListener("popstate", onPop);
      if (history.state?.worktree) history.back();
    };
  }, [open]);
}

function OpenWorktree() {
  const { data: projects = [] } = useProjects();
  const projectId = useUi((s) => s.selectedProjectId);
  const path = useUi((s) => s.selectedWorktreePath);
  const project = projects.find((p) => p.id === projectId);
  const { data: worktrees = [], isFetched } = useWorktrees(project?.id ?? "");
  const worktree = worktrees.find((w) => w.path === path);
  const gone = !project || (isFetched && !worktree);
  useEffect(() => {
    if (gone) history.back();
  }, [gone]);
  if (!project || !worktree) return null;
  return <WorktreeView key={worktree.path} project={project} worktree={worktree} onBack={() => history.back()} />;
}

function TabBar({ tab }: { tab: MobileTab }) {
  const setTab = useUi((s) => s.setMobileTab);
  const openDialog = useUi((s) => s.openDialog);
  const { data: sessions = [] } = useSessions();
  const { data: jobs = [] } = useJobs();
  const { data: projects = [] } = useProjects();
  const selected = useUi((s) => s.selectedProjectId);
  const waiting = sessions.filter((s) => sessionState(s) === "waiting").length;
  const gitProjects = projects.filter(isGit);
  const newProject = gitProjects.find((p) => p.id === selected) ?? gitProjects[0];

  return (
    <nav className="flex shrink-0 touch-none justify-around border-t border-line bg-bar pt-1.5 pb-safe">
      <TabButton icon={<InboxIcon size={20} />} label="Inbox" on={tab === "inbox"} badge={waiting} onClick={() => setTab("inbox")} />
      <TabButton icon={<FolderGit2 size={20} />} label="Projects" on={tab === "projects"} onClick={() => setTab("projects")} />
      <TabButton
        icon={<CalendarClock size={20} />}
        label="Jobs"
        on={tab === "jobs"}
        badge={needsUserCount(jobs)}
        onClick={() => setTab("jobs")}
      />
      <TabButton
        icon={<Plus size={20} />}
        label="New"
        on={false}
        onClick={() => (newProject ? openDialog({ kind: "newWorktree", projectId: newProject.id }) : setTab("projects"))}
      />
      <TabButton
        icon={<Settings size={20} />}
        label="Settings"
        on={false}
        onClick={() => openDialog({ kind: "settings", tab: "general" })}
      />
    </nav>
  );
}

function TabButton({
  icon,
  label,
  on,
  badge = 0,
  onClick,
}: {
  icon: ReactNode;
  label: string;
  on: boolean;
  badge?: number;
  onClick: () => void;
}) {
  return (
    <button
      onClick={onClick}
      className={clsx("relative flex min-w-14 flex-col items-center gap-0.5 px-1 text-[10px]", on ? "text-accent" : "text-faint")}
    >
      {icon}
      {label}
      {badge > 0 && (
        <span className="absolute -top-1 right-3 rounded-full bg-removed px-1.5 text-[10px] font-semibold text-white">{badge}</span>
      )}
    </button>
  );
}

function Inbox() {
  const { data: sessions = [] } = useSessions();
  const { data: projects = [] } = useProjects();
  const { data: jobs = [] } = useJobs();
  const setTab = useUi((s) => s.setMobileTab);
  const newest = [...sessions].sort((a, b) => b.stateSince - a.stateSince);
  const waiting = newest.filter((s) => sessionState(s) === "waiting");
  const working = newest.filter((s) => sessionState(s) === "working");
  const idle = newest.filter((s) => sessionState(s) === "idle");
  const idleWorktrees = [...new Set(idle.map((s) => s.worktreePath))];
  const jobsWaiting = needsUserCount(jobs);
  const nothing = waiting.length + working.length + idleWorktrees.length + jobsWaiting === 0;

  return (
    <div className="flex h-full flex-col overflow-y-auto px-3 pt-safe pb-4">
      <h1 className="px-1 pt-2 pb-1 text-[26px] font-bold">Inbox</h1>
      {nothing && (
        <p className="px-1 py-8 text-center text-[13px] text-faint">Nothing needs you, and no agent is running.</p>
      )}

      {(waiting.length > 0 || jobsWaiting > 0) && (
        <Section title="Needs you" warn>
          {waiting.map((s) => (
            <NeedsYouCard key={s.id} session={s} project={projectOfWorktree(projects, s.worktreePath)} />
          ))}
          {jobsWaiting > 0 && (
            <Card onOpen={() => setTab("jobs")}>
              <div className="flex items-center gap-2">
                <BellRing size={13} className="text-warn" />
                <span className="text-[15px] font-semibold">{plural(jobsWaiting, "job run")} waiting</span>
              </div>
            </Card>
          )}
        </Section>
      )}

      {working.length > 0 && (
        <Section title="Running">
          {working.map((s) => (
            <SessionCard key={s.id} session={s} project={projectOfWorktree(projects, s.worktreePath)}>
              <span className="truncate text-[12px] text-muted">{s.attention ?? stateLabel.working}</span>
            </SessionCard>
          ))}
        </Section>
      )}

      {idleWorktrees.length > 0 && (
        <Section title="To review">
          {idleWorktrees.map((path) => (
            <ReviewCard
              key={path}
              session={idle.find((s) => s.worktreePath === path)!}
              project={projectOfWorktree(projects, path)}
            />
          ))}
        </Section>
      )}
    </div>
  );
}

function Section({ title, warn, children }: { title: string; warn?: boolean; children: ReactNode }) {
  return (
    <section className="flex flex-col gap-2">
      <h2
        className={clsx(
          "px-1.5 pt-4 pb-0.5 text-[12px] font-semibold tracking-wide uppercase",
          warn ? "text-warn" : "text-faint",
        )}
      >
        {title}
      </h2>
      {children}
    </section>
  );
}

function Card({ warn, onOpen, children }: { warn?: boolean; onOpen: () => void; children: ReactNode }) {
  return (
    <div
      role="button"
      tabIndex={0}
      onClick={onOpen}
      onKeyDown={(e) => e.key === "Enter" && e.target === e.currentTarget && onOpen()}
      className={clsx(
        "flex flex-col gap-1.5 rounded-xl border p-3 text-left",
        warn ? "border-warn/35 bg-warn/6" : "border-line bg-panel",
      )}
    >
      {children}
    </div>
  );
}

function useOpenSession(session: SessionInfo, project: Project | undefined) {
  const select = useUi((s) => s.select);
  const setActive = useUi((s) => s.setActiveSession);
  return () => {
    if (!project) return;
    setActive(session.worktreePath, session.id);
    select(project.id, session.worktreePath);
  };
}

function SessionCard({
  session,
  project,
  warn,
  children,
}: {
  session: SessionInfo;
  project: Project | undefined;
  warn?: boolean;
  children?: ReactNode;
}) {
  const open = useOpenSession(session, project);
  return (
    <Card warn={warn} onOpen={open}>
      <div className="flex min-w-0 items-center gap-2">
        <ProjectLabel name={project?.name} />
        <span className="shrink-0 truncate text-[12px] text-faint">{session.title}</span>
      </div>
      <div className="flex min-w-0 items-center gap-2">
        <ActivityDot state={sessionState(session)} />
        <span className="min-w-0 flex-1 truncate text-[15px] font-semibold">{session.worktreePath.split("/").pop()}</span>
      </div>
      {children}
    </Card>
  );
}

function NeedsYouCard({ session, project }: { session: SessionInfo; project: Project | undefined }) {
  return (
    <SessionCard session={session} project={project} warn>
      {session.attention && <span className="text-[13px] text-muted">{session.attention}</span>}
      {session.kind === "chat" && <QuickAnswer session={session} />}
    </SessionCard>
  );
}

/** Allow or Deny from the inbox, only for a permission known to stay inside the worktree. */
function QuickAnswer({ session }: { session: SessionInfo }) {
  const chat = useChat(session.id);
  const request = chat?.open[0];
  if (!request || request.questions.length > 0 || !quickAllowable(request.tool, request.input, session.worktreePath))
    return null;
  return <QuickAnswerButtons session={session} request={request} />;
}

function QuickAnswerButtons({ session, request }: { session: SessionInfo; request: Permission }) {
  const { busy, error, answer } = useAnswer(session, request);
  return (
    <div className="flex flex-col gap-2" onClick={(e) => e.stopPropagation()}>
      <span className="rounded-lg bg-sidebar px-2.5 py-2 font-mono text-[12px] break-all">
        {request.tool}:{" "}
        {typeof request.input.command === "string"
          ? request.input.command
          : summary(request.tool, request.input, session.worktreePath)}
      </span>
      <div className="flex gap-2">
        <Button className="h-10 flex-1 text-removed" disabled={busy} onClick={() => answer({ kind: "deny", message: null })}>
          Deny
        </Button>
        <Button className="h-10 flex-1" variant="primary" disabled={busy} onClick={() => answer({ kind: "allow" })}>
          Allow
        </Button>
      </div>
      <ErrorText>{error}</ErrorText>
    </div>
  );
}

function ReviewCard({ session, project }: { session: SessionInfo; project: Project | undefined }) {
  const { data: status } = useWorktreeStatus(project && isGit(project) ? session.worktreePath : null, 30_000);
  return (
    <SessionCard session={session} project={project}>
      {status?.changedFiles.length ? (
        <span className="flex items-center gap-2 text-[12px] text-muted">
          <DiffStat insertions={status.insertions} deletions={status.deletions} />
          {plural(status.changedFiles.length, "file")} not committed
        </span>
      ) : (
        <span className="text-[12px] text-faint">{stateLabel.idle}</span>
      )}
    </SessionCard>
  );
}
