import clsx from "clsx";
import { CircleAlert, Copy, Info, X } from "lucide-react";

import { useNarrow } from "../lib/narrow";
import { useToasts } from "../lib/toast";
import { Button } from "./ui";

export function Toaster() {
  const toasts = useToasts((s) => s.toasts);
  const dismiss = useToasts((s) => s.dismiss);
  const keep = useToasts((s) => s.keep);
  const narrow = useNarrow();
  if (toasts.length === 0) return null;
  const shown = narrow ? toasts.slice(-1) : toasts;
  return (
    <div className="pointer-events-none fixed right-4 bottom-4 z-[60] flex w-80 flex-col gap-2 max-md:inset-x-2 max-md:top-0 max-md:bottom-auto max-md:w-auto max-md:pt-safe">
      {shown.map((t) => (
        <div
          key={t.id}
          role={t.kind === "error" ? "alert" : "status"}
          onPointerEnter={() => keep(t.id)}
          className="pointer-events-auto flex items-start gap-2 rounded-lg border border-line bg-elevated px-3 py-2.5 text-[13px] shadow-lg max-md:text-[15px]"
        >
          {t.kind === "error" ? (
            <CircleAlert size={15} className="mt-0.5 shrink-0 text-removed" />
          ) : (
            <Info size={15} className="mt-0.5 shrink-0 text-accent" />
          )}
          <span
            className={clsx(
              "selectable min-w-0 flex-1 leading-relaxed break-words",
              t.kind === "error" ? "text-fg" : "text-muted",
            )}
          >
            {t.message}
            {t.action && (
              <Button
                className="mt-1.5 flex h-6 px-2 text-xs max-md:h-9 max-md:text-[14px]"
                onClick={() => {
                  dismiss(t.id);
                  t.action?.run();
                }}
              >
                {t.action.label}
              </Button>
            )}
          </span>
          <button
            aria-label="Copy message"
            title="Copy"
            onClick={() => {
              navigator.clipboard.writeText(t.message);
              keep(t.id);
            }}
            className="text-faint hover:text-fg max-md:hidden"
          >
            <Copy size={14} />
          </button>
          <button
            aria-label="Dismiss"
            onClick={() => dismiss(t.id)}
            className="flex shrink-0 items-center justify-center text-faint hover:text-fg max-md:-my-2 max-md:-mr-2 max-md:size-10"
          >
            <X size={14} className="max-md:size-[18px]" />
          </button>
        </div>
      ))}
    </div>
  );
}
