import clsx from "clsx";
import { type KeyboardEvent, useEffect, useRef } from "react";

import { type ChangedFile } from "../lib/api";
import { plural } from "../lib/text";

export function FileList({
  files,
  error,
  empty,
  excluded,
  onExclude,
  comments,
  diffFile,
  onOpen,
  inSection,
}: {
  files: ChangedFile[] | undefined;
  error: unknown;
  empty: string;
  /** Files left out of the next commit; undefined hides the checkboxes. */
  excluded?: Set<string>;
  onExclude?: (update: (ex: Set<string>) => Set<string>) => void;
  comments: { file: string }[];
  diffFile: string | null;
  onOpen: (file: string | null) => void;
  /** Lines the rows up with the other lists in a branch section. */
  inSection?: boolean;
}) {
  function onKeyDown(e: KeyboardEvent) {
    if (!files?.length) return;
    const at = files.findIndex((f) => f.path === diffFile);
    if (e.key === "ArrowDown" || e.key === "ArrowUp") {
      e.preventDefault();
      const next = at < 0 ? 0 : Math.min(files.length - 1, Math.max(0, at + (e.key === "ArrowDown" ? 1 : -1)));
      onOpen(files[next].path);
    } else if (e.key === "Escape" && at >= 0) {
      e.preventDefault();
      onOpen(null);
    }
  }

  return (
    <div
      role="listbox"
      tabIndex={0}
      onKeyDown={onKeyDown}
      className={clsx("outline-none", inSection ? "-mx-2" : "px-2.5 py-2")}
    >
      {!!error && <p className="px-2 fs-panel text-removed">{String(error)}</p>}
      {files?.length === 0 && <p className="px-2 py-1 fs-panel text-faint">{empty}</p>}
      {files?.map((f) => (
        <ChangeRow
          key={f.path}
          file={f}
          checked={excluded ? !excluded.has(f.path) : undefined}
          onCheck={(on) =>
            onExclude?.((ex) => {
              const next = new Set(ex);
              if (on) next.delete(f.path);
              else next.add(f.path);
              return next;
            })
          }
          comments={comments.filter((c) => c.file === f.path).length}
          selected={f.path === diffFile}
          onOpen={() => onOpen(f.path === diffFile ? null : f.path)}
        />
      ))}
    </div>
  );
}

function ChangeRow({
  file,
  checked,
  onCheck,
  comments,
  selected,
  onOpen,
}: {
  file: ChangedFile;
  /** Whether the file goes into the next commit; undefined hides the checkbox. */
  checked?: boolean;
  onCheck: (on: boolean) => void;
  comments: number;
  selected: boolean;
  onOpen: () => void;
}) {
  const kind = changeKind(file.code);
  const slash = file.path.lastIndexOf("/");
  const row = useRef<HTMLDivElement>(null);
  useEffect(() => {
    if (selected) row.current?.scrollIntoView({ block: "nearest" });
  }, [selected]);
  return (
    <div
      ref={row}
      role="option"
      aria-selected={selected}
      onClick={onOpen}
      className={clsx("flex h-7 items-center gap-2 rounded-md px-2", selected ? "bg-selected" : "hover:bg-hover")}
      title={`${file.path} — click to view the diff, ↑↓ for the next file`}
    >
      {checked !== undefined && (
        <input
          type="checkbox"
          checked={checked}
          onClick={(e) => e.stopPropagation()}
          onChange={(e) => onCheck(e.target.checked)}
          title={checked ? "Included in the next commit" : "Left out of the next commit"}
          className="size-3.5 shrink-0 accent-[var(--accent)]"
        />
      )}
      <span className="min-w-0 truncate fs-panel">
        <span className={KIND_COLORS[kind]}>
          {file.path.slice(slash + 1)}
        </span>
        {slash > 0 && <span className="ml-1.5 text-faint">{file.path.slice(0, slash)}</span>}
      </span>
      <span className="ml-auto flex shrink-0 items-center gap-2">
        {comments > 0 && (
          <span className="rounded-full bg-accent px-1.5 fs-panel-xs text-accent-fg" title={plural(comments, "local comment")}>
            {comments}
          </span>
        )}
        {file.lines && (
          <span className="flex gap-1 font-mono fs-panel-sm tabular-nums">
            {file.lines.added > 0 && <span className="text-added">+{file.lines.added}</span>}
            {file.lines.removed > 0 && <span className="text-removed">−{file.lines.removed}</span>}
          </span>
        )}
      </span>
    </div>
  );
}

function changeKind(code: string): string {
  if (code === "??") return "U";
  if (CONFLICT_CODES.has(code)) return "!";
  const c = code.trim()[0] ?? "M";
  return c === "R" || c === "C" ? "R" : c;
}

const CONFLICT_CODES = new Set(["DD", "AU", "UD", "UA", "DU", "AA", "UU"]);

const KIND_COLORS: Record<string, string> = { A: "text-added", U: "text-added", D: "text-removed", "!": "text-warn" };
