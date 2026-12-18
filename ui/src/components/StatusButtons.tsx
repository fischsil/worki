import clsx from "clsx";
import { ArrowDownToLine, Coffee, LoaderCircle } from "lucide-react";

import { useKeepAwake } from "../lib/awake";
import { installUpdate, useUpdates } from "../lib/updates";
import { platform } from "../lib/platform";

/** Offers the newer release once one was found, and installs it on click. */
export function UpdateButton() {
  const { available, status, progress, error } = useUpdates();
  if (!available) return null;
  const installing = status === "installing";
  return (
    <button
      onClick={installUpdate}
      disabled={installing}
      title={
        error
          ? `The update failed: ${error}`
          : `worki ${available.version} is available. Installs it and restarts worki; agents in sandboxes and containers keep running.`
      }
      className="ml-auto flex h-7 items-center gap-1.5 rounded-md bg-accent px-2 text-[12px] font-medium text-accent-fg hover:brightness-110 disabled:opacity-80"
    >
      {installing ? <LoaderCircle size={12} className="animate-spin" /> : <ArrowDownToLine size={12} />}
      {installing
        ? progress !== null
          ? `Updating ${Math.round(progress * 100)}%`
          : "Updating…"
        : error
          ? "Retry update"
          : `Update to ${available.version}`}
    </button>
  );
}

export function KeepAwakeButton() {
  const [on, setOn] = useKeepAwake();
  return (
    <button
      onClick={() => setOn(!on)}
      aria-pressed={on}
      title={on ? `Keeping the ${platform.host} awake while agents run. Click to allow sleep.` : `Keep the ${platform.host} awake while agents run`}
      className={clsx(
        "flex size-7 items-center justify-center rounded-md hover:bg-hover",
        on ? "text-accent" : "text-faint hover:text-fg",
      )}
    >
      <Coffee size={14} />
    </button>
  );
}
