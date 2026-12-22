import clsx from "clsx";
import type { ReactNode } from "react";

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

/** A screen of the library: a header, then a scrolling body that opens with a short intro. */
export function LibraryView({ icon, title, count, actions, intro, children }: { icon: ReactNode; title: string; count: ReactNode; actions: ReactNode; intro: string; children: ReactNode }) {
  return (
    <div className="main-view flex h-full flex-col">
      <ViewHeader icon={icon} title={title} count={count}>
        <span className="ml-auto" />
        {actions}
      </ViewHeader>
      <div className="pane flex min-h-0 flex-1">
        <div className="flex min-h-0 flex-1 flex-col gap-3 overflow-y-auto px-5 py-4 text-[13px]">
          <p className="max-w-[720px] text-xs text-muted">{intro}</p>
          {children}
        </div>
      </div>
    </div>
  );
}
