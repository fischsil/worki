import clsx from "clsx";
import { ChevronLeft } from "lucide-react";
import type { ReactNode } from "react";

export function MobilePage({
  title,
  actions,
  className,
  children,
}: {
  title: string;
  actions?: ReactNode;
  className?: string;
  children: ReactNode;
}) {
  return (
    <div className={clsx("flex h-full flex-col overflow-y-auto px-3 pt-safe pb-4", className)}>
      <div className="flex items-center pt-2 pl-1">
        <h1 className="flex-1 text-[26px] font-bold">{title}</h1>
        {actions}
      </div>
      {children}
    </div>
  );
}

export function BackButton({ label, onClick }: { label: string; onClick: () => void }) {
  return (
    <button onClick={onClick} className="flex h-11 flex-1 items-center text-[15px] text-accent">
      <ChevronLeft size={20} />
      {label}
    </button>
  );
}

export function MobileSection({ title, warn, children }: { title: string; warn?: boolean; children: ReactNode }) {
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

export function MobileCard({ warn, onOpen, children }: { warn?: boolean; onOpen: () => void; children: ReactNode }) {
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
