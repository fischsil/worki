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

const BAR = "flex shrink-0 flex-wrap items-center gap-1.5 border-b border-line px-2 py-1.5";

/** The buttons of a bar, kept together on one line. */
export function BarActions({ children }: { children: ReactNode }) {
  return <span className="ml-auto flex flex-wrap items-center justify-end gap-1.5 whitespace-nowrap">{children}</span>;
}

/** The bar on top of a list or detail box, for its actions. */
export function PaneBar({ className, children }: { className?: string; children: ReactNode }) {
  return <div className={clsx(BAR, className)}>{children}</div>;
}

/** A bar on top of the detail box that the open item fills with its actions; hidden while empty. */
export function usePaneBar() {
  const [slot, setSlot] = useState<HTMLElement | null>(null);
  return {
    bar: <div ref={setSlot} className={clsx(BAR, "justify-end empty:hidden")} />,
    portal: (actions: ReactNode) => slot && createPortal(<BarActions>{actions}</BarActions>, slot),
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
    <PaneBar>
      {write && <ChangeWithPrompt label="Create with agent" placeholder={write.placeholder} onChange={write.onWrite} />}
      <IconButton label={`New ${noun}`} onClick={onNew}>
        <Plus size={14} />
      </IconButton>
      {children}
    </PaneBar>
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
