import clsx from "clsx";
import { BellRing, CalendarClock, FolderGit2, Inbox as InboxIcon, Plus, Settings, Workflow as WorkflowIcon } from "lucide-react";
import { type ReactNode, useEffect } from "react";

import { isGit, type Project, projectOfWorktree, type SessionInfo } from "../lib/api";
import { useBackCloses } from "../lib/back";
import { useChat } from "../lib/chat";
import { needsUserCount } from "../lib/jobs";
import { useAgentCommand, useJobs, useProjects, useSessions, useWorktrees, useWorktreeStatus } from "../lib/queries";
import { AgentIcon } from "./AgentIcon";
import { InstallCard } from "./InstallApp";
import { quickAllowable } from "../lib/risk";
import { type MobileTab, openSession, useUi } from "../lib/store";
import { plural } from "../lib/text";
import { ActivityDot, sessionState, stateLabel } from "./ActivityDot";
import { useAnswer } from "./ChatCards";
import { summary } from "./ChatTools";
import { type Permission } from "./ChatView";
import { MobileCard, MobilePage, MobileSection } from "./MobileCards";
import { MobileJobs } from "./MobileJobs";
import { MobileWorkflows, useWorkflowRunsNeedingYou, WorkflowRunCard } from "./MobileWorkflowRuns";
import { MobileProjects } from "./MobileProjects";
import { MobileSettings } from "./MobileSettings";
import { PullToReload } from "./PullToReload";
import { Button, DiffStat, ErrorText, ProjectLabel } from "./ui";
import { RemoveWorktreeButton } from "./worktreeActions";
import { WorktreeView } from "./WorktreeView";

const TABS: Record<MobileTab, ReactNode> = {
  inbox: <Inbox />,
  projects: <MobileProjects />,
  jobs: <MobileJobs />,
  workflows: <MobileWorkflows />,
  settings: <MobileSettings />,
};

/** The phone layout (ADR 0022): one screen at a time, an inbox as home, the worktree on top. */
export function MobileShell() {
  const tab = useUi((s) => s.mobileTab);
  const open = useUi((s) => s.mobileWorktreeOpen);
  const setTab = useUi((s) => s.setMobileTab);
  const job = useUi((s) => s.focusedJob);
  const focusJob = useUi((s) => s.focusJob);
  const closeWorktree = useUi((s) => s.closeMobileWorktree);
  useBackCloses(tab !== "inbox", () => setTab("inbox"));
  useBackCloses(tab === "jobs" && job !== null, () => focusJob(null));
  useBackCloses(open, closeWorktree);

  return (
    <div className="flex h-full flex-col bg-sidebar">
      <PullToReload className="min-h-0 flex-1">
        {open ? <OpenWorktree /> : TABS[tab]}
      </PullToReload>
      {!open && <TabBar tab={tab} />}
    </div>
  );
}

function OpenWorktree() {
  const close = useUi((s) => s.closeMobileWorktree);
  const { data: projects = [], isSuccess: projectsLoaded } = useProjects();
  const projectId = useUi((s) => s.selectedProjectId);
  const path = useUi((s) => s.selectedWorktreePath);
  const project = projects.find((p) => p.id === projectId);
  const { data: worktrees = [], isSuccess: worktreesLoaded } = useWorktrees(projectId ?? "");
  const worktree = worktrees.find((w) => w.path === path);
  const gone = project ? worktreesLoaded && !worktree : projectsLoaded;
  useEffect(() => {
    if (gone) close();
  }, [gone, close]);
  if (!project || !worktree) return null;
  return <WorktreeView key={worktree.path} project={project} worktree={worktree} onBack={close} />;
}

function TabBar({ tab }: { tab: MobileTab }) {
  const setTab = useUi((s) => s.setMobileTab);
  const openDialog = useUi((s) => s.openDialog);
  const { data: sessions = [] } = useSessions();
  const { data: jobs = [] } = useJobs();
  const { data: projects = [] } = useProjects();
  const selected = useUi((s) => s.selectedProjectId);
  const project = projects.find((p) => p.id === selected) ?? projects[0];
  const runsNeedingYou = useWorkflowRunsNeedingYou();
  const waiting = sessions.filter((s) => sessionState(s) === "waiting").length + runsNeedingYou.length;

  return (
    <nav className="flex shrink-0 touch-none justify-around border-t border-line bg-bar pt-2 pb-safe">
      <TabButton icon={<InboxIcon size={24} />} label="Inbox" on={tab === "inbox"} badge={waiting} onClick={() => setTab("inbox")} />
      <TabButton icon={<FolderGit2 size={24} />} label="Projects" on={tab === "projects"} onClick={() => setTab("projects")} />
      <TabButton
        icon={<CalendarClock size={24} />}
        label="Jobs"
        on={tab === "jobs"}
        badge={needsUserCount(jobs)}
        onClick={() => setTab("jobs")}
      />
      <TabButton
        icon={<WorkflowIcon size={24} />}
        label="Workflows"
        on={tab === "workflows"}
        onClick={() => setTab("workflows")}
      />
      <TabButton
        icon={<Plus size={24} />}
        label="New"
        on={false}
        onClick={() => openDialog(project ? { kind: "newWorktree", projectId: project.id } : { kind: "newProject" })}
      />
      <TabButton
        icon={<Settings size={24} />}
        label="Settings"
        on={tab === "settings"}
        onClick={() => setTab("settings")}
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
      className={clsx("relative flex min-h-12 min-w-16 flex-col items-center gap-1 px-1 text-[11px]", on ? "text-accent" : "text-faint")}
    >
      {icon}
      {label}
      {badge > 0 && (
        <span className="absolute -top-1 right-3 rounded-full bg-removed px-1.5 text-[11px] font-semibold text-white">{badge}</span>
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
  const runs = useWorkflowRunsNeedingYou();
  const nothing = waiting.length + working.length + idleWorktrees.length + jobsWaiting + runs.length === 0;

  return (
    <MobilePage title="Inbox">
      <InstallCard />
      {nothing && (
        <p className="px-1 py-8 text-center text-[13px] text-faint">Nothing needs you, and no agent is running.</p>
      )}

      {(waiting.length > 0 || jobsWaiting > 0 || runs.length > 0) && (
        <MobileSection title="Needs you" warn>
          {waiting.map((s) => (
            <NeedsYouCard key={s.id} session={s} project={projectOfWorktree(projects, s.worktreePath)} />
          ))}
          {runs.map((run) => (
            <WorkflowRunCard key={run.id} run={run} />
          ))}
          {jobsWaiting > 0 && (
            <MobileCard onOpen={() => setTab("jobs")}>
              <div className="flex items-center gap-2">
                <BellRing size={13} className="text-warn" />
                <span className="text-[15px] font-semibold">{plural(jobsWaiting, "job run")} {jobsWaiting === 1 ? "needs" : "need"} you</span>
              </div>
            </MobileCard>
          )}
        </MobileSection>
      )}

      {working.length > 0 && (
        <MobileSection title="Running">
          {working.map((s) => (
            <SessionCard key={s.id} session={s} project={projectOfWorktree(projects, s.worktreePath)}>
              <span className="truncate text-[12px] text-muted">{s.attention ?? stateLabel.working}</span>
            </SessionCard>
          ))}
        </MobileSection>
      )}

      {idleWorktrees.length > 0 && (
        <MobileSection title="To review">
          {idleWorktrees.map((path) => (
            <ReviewCard
              key={path}
              session={idle.find((s) => s.worktreePath === path)!}
              project={projectOfWorktree(projects, path)}
            />
          ))}
        </MobileSection>
      )}
    </MobilePage>
  );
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
  const open = () => project && openSession(project.id, session);
  const command = useAgentCommand(session.profileId);
  const name = session.worktreePath.split("/").pop()!;
  const removable = project && isGit(project) && session.worktreePath !== project.repoPath;
  return (
    <MobileCard warn={warn} onOpen={open}>
      <div className="flex min-w-0 items-center gap-2">
        <ProjectLabel name={project?.name} />
        {command ? (
          <span title={session.title}>
            <AgentIcon command={command} size={16} />
          </span>
        ) : (
          <span className="shrink-0 truncate text-[12px] text-faint">{session.title}</span>
        )}
      </div>
      <div className="flex min-w-0 items-center gap-2">
        <ActivityDot state={sessionState(session)} />
        <span className="min-w-0 flex-1 truncate text-[15px] font-semibold">{name}</span>
        {removable && (
          <RemoveWorktreeButton projectId={project.id} path={session.worktreePath} name={name} className="-my-2.5 -mr-2" />
        )}
      </div>
      {children}
    </MobileCard>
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
        <Button className="flex-1 text-removed" disabled={busy} onClick={() => answer({ kind: "deny", message: null })}>
          Deny
        </Button>
        <Button className="flex-1" variant="primary" disabled={busy} onClick={() => answer({ kind: "allow" })}>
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
