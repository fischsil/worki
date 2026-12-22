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
