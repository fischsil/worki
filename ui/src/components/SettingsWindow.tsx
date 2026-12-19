import clsx from "clsx";
import { ChevronRight, X } from "lucide-react";
import { type ReactNode, useEffect, useRef, useState } from "react";

import { useBackCloses } from "../lib/back";
import { useNarrow } from "../lib/narrow";

import { BackButton } from "./MobileCards";
import { IconButton } from "./ui";

export interface SettingsPage<T extends string> {
  id: T;
  label: string;
  about?: string;
  icon: ReactNode;
}

/** A window of settings pages: the pages listed on the left, the current one on the right. On a
 * phone it fills the screen and shows the list or one page. Escape, a click outside and the close
 * button call `onClose`. */
export function SettingsWindow<T extends string>({
  label,
  heading,
  pages,
  current,
  onSelect,
  onClose,
  danger,
  pageOnly,
  children,
}: {
  label: string;
  heading: string;
  pages: SettingsPage<T>[];
  current: T;
  onSelect: (page: T) => void;
  onClose: () => void;
  /** A dangerous action below the pages. */
  danger?: { label: string; icon: ReactNode; onSelect: () => void };
  /** On a phone the list of pages is elsewhere: this shows the current page, and Back closes it. */
  pageOnly?: boolean;
  children: ReactNode;
}) {
  const close = useRef(onClose);
  close.current = onClose;
  useBackCloses(true, onClose);
  useEffect(() => {
    const onKey = (e: KeyboardEvent) => e.key === "Escape" && close.current();
    window.addEventListener("keydown", onKey);
    return () => window.removeEventListener("keydown", onKey);
  }, []);
  const narrow = useNarrow();
  const [picked, setPicked] = useState(false);
  const listing = !pageOnly && !picked;
  useBackCloses(narrow && picked, () => setPicked(false));

  if (narrow) {
    return (
      <div data-overlay role="dialog" aria-label={label} className="fixed inset-0 z-50 flex flex-col bg-elevated">
        <header className="flex shrink-0 items-center border-b border-line px-2 pt-safe pb-1.5">
          {listing ? (
            <span className="flex-1 px-2 text-[17px] font-semibold">{heading}</span>
          ) : (
            <BackButton label={heading} onClick={pageOnly ? onClose : () => setPicked(false)} />
          )}
          {!pageOnly && (
            <IconButton label={`Close ${label.toLowerCase()}`} onClick={onClose}>
              <X size={18} />
            </IconButton>
          )}
        </header>
        {listing ? (
          <nav className="flex min-h-0 flex-1 flex-col overflow-y-auto p-2">
            {pages.map((p) => (
              <button
                key={p.id}
                onClick={() => {
                  onSelect(p.id);
                  setPicked(true);
                }}
                className="flex h-12 shrink-0 items-center gap-3 rounded-md px-3 text-left text-[15px] text-fg"
              >
                {p.icon}
                <span className="flex-1">{p.label}</span>
                <ChevronRight size={16} className="text-faint" />
              </button>
            ))}
            {danger && (
              <button
                onClick={danger.onSelect}
                className="flex h-12 shrink-0 items-center gap-3 rounded-md px-3 text-left text-[15px] text-removed"
              >
                {danger.icon}
                {danger.label}
              </button>
            )}
          </nav>
        ) : (
          <div className="flex min-h-0 flex-1 flex-col">{children}</div>
        )}
      </div>
    );
  }

  return (
    <div
      data-overlay
      className="fixed inset-0 z-50 flex items-center justify-center bg-black/25 p-8 backdrop-blur-[1px]"
      onMouseDown={(e) => e.target === e.currentTarget && onClose()}
    >
      <div
        role="dialog"
        aria-label={label}
        className="flex h-[min(760px,88vh)] w-[min(980px,94vw)] overflow-hidden rounded-xl border border-line bg-elevated shadow-2xl"
      >
        <nav className="flex w-52 shrink-0 flex-col gap-0.5 border-r border-line bg-panel/60 p-2">
          <div className="truncate px-2 pt-2 pb-3 text-[11px] font-semibold tracking-wide text-faint uppercase">
            {heading}
          </div>
          {pages.map((p) => (
            <button
              key={p.id}
              onClick={() => onSelect(p.id)}
              className={clsx(
                "flex h-8 items-center gap-2 rounded-md px-2 text-left text-[13px]",
                p.id === current ? "bg-selected font-medium text-fg" : "text-muted hover:bg-hover hover:text-fg",
              )}
            >
              {p.icon}
              {p.label}
            </button>
          ))}
          {danger && (
            <button
              onClick={danger.onSelect}
              className="mt-auto flex h-8 items-center gap-2 rounded-md px-2 text-left text-[13px] text-removed hover:bg-hover"
            >
              {danger.icon}
              {danger.label}
            </button>
          )}
        </nav>

        <div className="relative flex min-w-0 flex-1 flex-col">
          <IconButton label={`Close ${label.toLowerCase()}`} onClick={onClose} className="absolute top-4 right-4 z-10">
            <X size={15} />
          </IconButton>
          {children}
        </div>
      </div>
    </div>
  );
}
