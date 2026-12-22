import clsx from "clsx";
import { type ReactNode, useEffect, useState } from "react";
import {
  ArrowUp,
  ChevronLeft,
  Folder,
  GitBranch,
  GitCompareArrows,
  MoreHorizontal,
  PanelBottom,
  X,
} from "lucide-react";

import { kbd, modKey } from "../lib/platform";
import { branchName, isGit, type Project, remoteDefaultBase, type Worktree, worktreeLabel } from "../lib/api";
import { useBranchChanges, useCompareBase, useWorktreeStatus } from "../lib/queries";
import { type ReviewComment, useWorktreeComments } from "../lib/review";
import { useNarrow } from "../lib/narrow";
import { type MobilePane, useUi } from "../lib/store";
import { plural } from "../lib/text";
import { BranchCommits, BranchStatus, ConflictBox, Section } from "./BranchPanel";
import { CommitBox } from "./CommitBox";
import { PrSection } from "./PrSection";
import { DiffView } from "./DiffView";
import { OpenInMenu } from "./OpenInMenu";
import { ResizeHandle } from "./ResizeHandle";
import { SessionArea } from "./SessionArea";
import { TerminalPanel, terminalPanelName } from "./TerminalPanel";
import { DiffStat, Hint, IconButton } from "./ui";
import { Menu } from "./Menu";
import { WorktreeIsolationBadge } from "./WorktreeIsolation";
import { worktreeActions } from "./worktreeActions";
import { ReviewBar } from "./ReviewBar";
import { FileList } from "./FileList";

/** `onBack`: the phone layout's Back button. */
export function WorktreeView({ project, worktree, onBack }: { project: Project; worktree: Worktree; onBack?: () => void }) {
  const openDialog = useUi((s) => s.openDialog);
  const git = isGit(project);
  const narrow = useNarrow();
  const mobilePane = useUi((s) => s.mobilePane);
  const setMobilePane = useUi((s) => s.setMobilePane);
  const changesToggled = useUi((s) => s.showChanges);
  const showChanges = (narrow ? mobilePane !== "sessions" : changesToggled) && git;
  const toggleChanges = useUi((s) => s.toggleChanges);
  const showTerminal = useUi((s) => s.showTerminal);
  const toggleTerminal = useUi((s) => s.toggleTerminal);
  const { data: status, error } = useWorktreeStatus(git ? worktree.path : null, 5_000);
  const [diffFile, setDiffFile] = useState<string | null>(null);
  const [focus, setFocus] = useState<{ id: string } | null>(null);
  const [diffExpanded, setDiffExpanded] = useState(false);
  const shownDiff = showChanges ? diffFile : null;
  const diffOpen = !!shownDiff;
  const expanded = diffOpen && diffExpanded;
  const toggleExpanded = () => setDiffExpanded((e) => !e);
  useEffect(() => {
    if (!diffOpen) return;
    const onKey = (e: globalThis.KeyboardEvent) => {
      if (modKey(e) && !e.shiftKey && e.key.toLowerCase() === "i") {
        e.preventDefault();
        toggleExpanded();
      }
    };
    window.addEventListener("keydown", onKey);
    return () => window.removeEventListener("keydown", onKey);
  }, [diffOpen]);
  const openFile = (file: string | null) => {
    setDiffFile(file);
    if (!file) setDiffExpanded(false);
    setFocus(null);
  };
  const openComment = (c: ReviewComment) => {
    setDiffFile(c.file);
    setFocus({ id: c.id });
  };
  const widths = useUi((s) => s.panelWidths);
  const comments = useWorktreeComments(worktree.path);
  const scope = useUi((s) => s.changesScope);
  const setScope = useUi((s) => s.setChangesScope);
  const base = useCompareBase(worktree.path, git ? (worktree.base ?? remoteDefaultBase(project)) : null);
  const hasBranchTab = !!base;
  const onBase = !!worktree.branch && !!base && branchName(base) === worktree.branch;
  const tab = scope === "branch" && hasBranchTab ? "branch" : "uncommitted";
  const branchScope = tab === "branch";
  const branch = useBranchChanges(worktree.path, base);
  const pending = comments.length;
  const [excluded, setExcluded] = useState<Set<string>>(new Set());

  const changesBody = () => (
    <>
      <div className={clsx("selectable flex min-h-0 flex-1 flex-col", tab === "uncommitted" && "overflow-y-auto")}>
        {tab === "uncommitted" && (
          <>
            <FileList
              files={status?.changedFiles}
              error={error}
              empty="No uncommitted changes."
              excluded={excluded}
              onExclude={setExcluded}
              comments={comments}
              diffFile={diffFile}
              onOpen={openFile}
            />
            {status?.conflicts.length ? (
              <ConflictBox worktreePath={worktree.path} files={status.conflicts} stopped={status.stopped} />
            ) : !!status?.changedFiles.length && (
              <CommitBox
                worktreePath={worktree.path}
                files={status.changedFiles.map((f) => f.path).filter((p) => !excluded.has(p))}
                total={status.changedFiles.length}
              />
            )}
          </>
        )}

        {tab === "branch" && base && (
          <>
            {worktree.branch && branch.data && (
              <BranchStatus
                projectId={project.id}
                worktreePath={worktree.path}
                branch={worktree.branch}
                base={base}
                ahead={branch.data.commits}
                behind={branch.data.behind}
              />
            )}
            <BranchCommits worktreePath={worktree.path} base={base} />
            <Section
              scroll
              className="min-h-24 flex-1"
              title={`Files changed vs ${base}${branch.data ? ` (${branch.data.files.length})` : ""}`}
              aside={branch.data && <DiffStat insertions={branch.data.insertions} deletions={branch.data.deletions} />}
            >
              <FileList
                files={branch.data?.files}
                error={branch.error}
                empty={`Nothing changed since ${base}.`}
                inSection
                comments={comments}
                diffFile={diffFile}
                onOpen={openFile}
              />
            </Section>
            {worktree.branch && !onBase && <PrSection worktree={worktree} base={base} />}
          </>
        )}
      </div>
      <ReviewBar worktreePath={worktree.path} onOpen={openComment} />
    </>
  );

  if (narrow) {
    const pick = (pane: MobilePane) => {
      setMobilePane(pane);
      if (pane !== "sessions") setScope(pane);
      openFile(null);
    };
    return (
      <div className="flex h-full flex-col bg-panel">
        <header className="flex shrink-0 items-center gap-1 border-b border-line bg-bar px-1.5 pt-safe pb-1.5">
          <button onClick={onBack} className="flex h-9 shrink-0 items-center pr-1 text-[15px] text-accent">
            <ChevronLeft size={22} />
            Back
          </button>
          <div className="flex min-w-0 flex-1 flex-col items-center">
            <h1 className="max-w-full truncate text-[15px] font-semibold">{worktreeLabel(worktree)}</h1>
            <span className="max-w-full truncate text-[11px] text-faint">{project.name}</span>
          </div>
          <Menu
            trigger={(toggle) => (
              <IconButton label="More actions" onClick={toggle} className="size-9">
                <MoreHorizontal size={18} />
              </IconButton>
            )}
            items={worktreeActions(project, worktree, openDialog)}
          />
        </header>
        {git && (
          <div className="flex shrink-0 gap-0.5 border-b border-line bg-bar px-3 pb-2">
            <Segment on={mobilePane === "sessions"} onClick={() => pick("sessions")}>
              Sessions
            </Segment>
            <Segment on={mobilePane === "uncommitted"} onClick={() => pick("uncommitted")}>
              Changes{!!status?.changedFiles.length && <span className="text-faint"> {status.changedFiles.length}</span>}
            </Segment>
            {hasBranchTab && (
              <Segment on={mobilePane === "branch"} onClick={() => pick("branch")}>
                Branch
              </Segment>
            )}
          </div>
        )}
        <div className="flex min-h-0 flex-1 flex-col">
          {mobilePane === "sessions" || !git ? (
            <SessionArea project={project} worktree={worktree} />
          ) : shownDiff ? (
            <div className="diff-wrap min-h-0 flex-1">
              <DiffView
                key={`${shownDiff}:${branchScope}`}
                worktreePath={worktree.path}
                file={shownDiff}
                base={branchScope ? base : null}
                focus={focus}
                expanded
                onClose={() => openFile(null)}
              />
            </div>
          ) : (
            <div className="flex min-h-0 flex-1 flex-col bg-bar pb-safe">{changesBody()}</div>
          )}
        </div>
      </div>
    );
  }

  return (
    <div className="main-view flex h-full flex-col">
      <header data-tauri-drag-region className="main-view-header flex h-13 shrink-0 items-center gap-3.5 border-b border-line bg-bar px-5">
        {git ? (
          <Hint title={worktree.branch ? `Branch ${worktree.branch}` : "Detached HEAD: no branch checked out"} className="text-muted">
            <GitBranch size={15} />
          </Hint>
        ) : (
          <Hint title="A folder without git: no branches, changes or pull requests" className="text-muted">
            <Folder size={15} />
          </Hint>
        )}
        <div data-tauri-drag-region className="flex min-w-0 flex-1 items-baseline gap-2">
          <h1 className="truncate text-[14px] font-semibold">{worktreeLabel(worktree)}</h1>
          <span className="truncate text-xs text-faint">{project.name}</span>
        </div>
        <WorktreeIsolationBadge project={project} worktree={worktree} />
        <OpenInMenu projectId={project.id} path={worktree.path} file={shownDiff} />
        <Menu
          trigger={(toggle) => (
            <IconButton label="More actions" onClick={toggle}>
              <MoreHorizontal size={15} />
            </IconButton>
          )}
          items={worktreeActions(project, worktree, openDialog)}
        />
        <IconButton
          label={`${showTerminal ? "Hide" : "Show"} ${terminalPanelName(project)} (⌃\`)`}
          onClick={toggleTerminal}
          className={clsx(showTerminal && "text-fg")}
        >
          <PanelBottom size={14} />
        </IconButton>
        {git && (
          <IconButton
            label={`${showChanges ? "Hide" : "Show"} changes (${kbd("⌘J")})${pending > 0 ? ` · ${plural(pending, "local comment")}` : ""}`}
            onClick={toggleChanges}
            className={clsx("relative", showChanges && "text-fg")}
          >
            <GitCompareArrows size={14} />
            {pending > 0 && (
              <span className="absolute -top-0.5 -right-0.5 flex size-3.5 items-center justify-center rounded-full bg-accent text-[9px] font-semibold text-accent-fg">
                {pending}
              </span>
            )}
          </IconButton>
        )}
      </header>

      <div className="main-view-panes flex min-h-0 flex-1 overflow-hidden">
        <section className={clsx("pane min-h-0 min-w-[240px] flex-1 flex-col", expanded ? "hidden" : "flex")}>
          <div className="min-h-0 flex-1">
            <SessionArea project={project} worktree={worktree} />
          </div>
        </section>

        {shownDiff && (
          <section
            className={clsx("pane relative min-h-0 border-l border-line", expanded ? "min-w-0 flex-1" : "shrink-0")}
            style={{ width: expanded ? undefined : widths.diff }}
          >
            {!expanded && <ResizeHandle panel="diff" edge="left" />}
            <DiffView
              key={`${shownDiff}:${branchScope}`}
              worktreePath={worktree.path}
              file={shownDiff}
              base={branchScope ? base : null}
              focus={focus}
              expanded={expanded}
              onToggleExpand={toggleExpanded}
              onClose={() => openFile(null)}
            />
          </section>
        )}

        {showChanges && (
          <aside className="pane relative flex min-h-0 shrink-0 flex-col border-l border-line bg-bar" style={{ width: widths.changes }}>
            <ResizeHandle panel="changes" edge="left" />
            <div className="flex h-13 shrink-0 items-center gap-2 border-b border-line px-4">
              {(["uncommitted", "branch"] as const)
                .filter((t) => t === "uncommitted" || hasBranchTab)
                .map((t) => (
                  <button
                    key={t}
                    onClick={() => setScope(t)}
                    title={
                      t === "uncommitted"
                        ? "What you haven't committed yet"
                        : `This branch compared with ${base}: commits, pull request and all changed files`
                    }
                    className={clsx(
                      "flex h-8 items-center gap-1.5 rounded-md px-3 fs-panel",
                      tab === t ? "bg-selected font-medium text-fg" : "text-muted hover:bg-hover hover:text-fg",
                    )}
                  >
                    {t === "uncommitted" ? "Changes" : "Branch"}
                    {t === "uncommitted" && !!status?.changedFiles.length && (
                      <span className="fs-panel-sm text-faint" title="Uncommitted files">
                        {status.changedFiles.length}
                      </span>
                    )}
                    {t === "branch" && status?.upstream && status.ahead > 0 && (
                      <span
                        className={clsx(
                          "flex items-center gap-0.5 fs-panel-sm font-medium",
                          status.behind > 0 ? "text-warn" : "text-accent",
                        )}
                        title={
                          status.behind > 0
                            ? `Rebased: force push to replace ${status.upstream}`
                            : `${plural(status.ahead, "commit")} to push to ${status.upstream}`
                        }
                      >
                        <ArrowUp size={11} />
                        {status.ahead}
                      </span>
                    )}
                  </button>
                ))}
              <IconButton label={kbd("Close (⌘J)")} onClick={toggleChanges} className="ml-auto">
                <X size={14} />
              </IconButton>
            </div>

            {changesBody()}
          </aside>
        )}
      </div>
      {showTerminal && <TerminalPanel project={project} worktree={worktree} />}
    </div>
  );
}

function Segment({ on, onClick, children }: { on: boolean; onClick: () => void; children: ReactNode }) {
  return (
    <button
      onClick={onClick}
      className={clsx(
        "h-8 flex-1 rounded-md text-[13px]",
        on ? "bg-selected font-semibold text-fg" : "text-muted",
      )}
    >
      {children}
    </button>
  );
}
