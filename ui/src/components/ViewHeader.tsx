import clsx from "clsx";
import { Plus } from "lucide-react";
import { type ReactNode, useState } from "react";
import { createPortal } from "react-dom";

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

/** Where a screen's detail box puts its Save actions: the right of the screen's header. */
export function useHeaderActions() {
  const [slot, setSlot] = useState<HTMLElement | null>(null);
  return {
    slot: <div ref={setSlot} className="ml-auto flex items-center gap-2" />,
    portal: (actions: ReactNode) => slot && createPortal(actions, slot),
  };
}

/** The actions on top of the list box of the Jobs, Workflows and Experts screens. */
export function ListBar({
  noun,
  onNew,
  write,
  children,
}: {
  noun: string;
  onNew: () => void;
  write?: { placeholder: string; onWrite: (request: string) => Promise<void> };
  children?: ReactNode;
}) {
  return (
    <div className="flex shrink-0 items-center gap-1 border-b border-line px-2 py-1.5">
      {write && <ChangeWithPrompt label="Create with agent" placeholder={write.placeholder} onChange={write.onWrite} />}
      <IconButton label={`New ${noun}`} onClick={onNew}>
        <Plus size={14} />
      </IconButton>
      {children}
    </div>
  );
}

/** The selected row of an item that is not saved yet. */
export function NewRow({ noun }: { noun: string }) {
  return (
    <span role="listitem" aria-current className="rounded-md bg-selected px-2.5 py-1.5 font-semibold">
      New {noun}
    </span>
  );
}

/** The list box of the Workflows and Experts screens. */
export function LibraryList({
  noun,
  writePlaceholder,
  onWrite,
  onNew,
  children,
}: {
  noun: string;
  writePlaceholder: string;
  onWrite: (request: string) => Promise<void>;
  onNew: () => void;
  children: ReactNode;
}) {
  return (
    <ResizablePane panel="libraryList" edge="right" className="flex-col">
      <ListBar noun={noun} onNew={onNew} write={{ placeholder: writePlaceholder, onWrite }} />
      <div role="list" className="flex min-h-0 flex-1 flex-col gap-0.5 overflow-y-auto p-1.5 text-[13px]">
        {children}
      </div>
    </ResizablePane>
  );
}
