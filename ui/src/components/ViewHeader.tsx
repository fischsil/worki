import clsx from "clsx";
import { Plus } from "lucide-react";
import type { ReactNode } from "react";

import { ChangeWithPrompt } from "./ChangeWithPrompt";
import { ResizablePane } from "./ResizeHandle";
import { IconButton } from "./ui";

export function ViewHeader({ icon, title, count, className, children }: { icon?: ReactNode; title?: string; count?: ReactNode; className?: string; children?: ReactNode }) {
  return (
    <header data-tauri-drag-region className={clsx("main-view-header flex h-13 shrink-0 items-center gap-3 border-b border-line bg-bar px-5", className)}>
      {icon}
      {title && <h1 className="text-[14px] font-semibold">{title}</h1>}
      {count && <span className="text-xs text-muted">{count}</span>}
      {children}
    </header>
  );
}

/** The list box of the Workflows and Experts screens, with the same actions on top. */
export function LibraryList({
  noun,
  writePlaceholder,
  onWrite,
  onNew,
  actions,
  children,
}: {
  noun: string;
  writePlaceholder: string;
  onWrite: (request: string) => Promise<void>;
  onNew: () => void;
  actions?: ReactNode;
  children: ReactNode;
}) {
  return (
    <ResizablePane panel="libraryList" edge="right" className="flex-col">
      <div className="flex items-center gap-1 border-b border-line px-2 py-1.5">
        <ChangeWithPrompt label="Write with a prompt" placeholder={writePlaceholder} onChange={onWrite} />
        <IconButton label={`New ${noun}`} onClick={onNew}>
          <Plus size={14} />
        </IconButton>
        <span className="flex-1" />
        {actions}
      </div>
      <div role="list" className="flex min-h-0 flex-1 flex-col gap-0.5 overflow-y-auto p-1.5 text-[13px]">
        {children}
      </div>
    </ResizablePane>
  );
}
