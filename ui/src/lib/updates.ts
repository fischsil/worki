import { useEffect } from "react";
import { create } from "zustand";

import { api, errorMessage } from "./api";
import { isNarrow } from "./narrow";
import { useUi } from "./store";
import { offers } from "./transport";

/** How often worki looks for a new release while it runs. */
const CHECK_EVERY = 6 * 60 * 60 * 1000;
/** The first look waits a little, so it doesn't slow down starting. */
const FIRST_CHECK = 10_000;

interface UpdateState {
  /** A newer release, found on GitHub. */
  available: { version: string } | null;
  status: "idle" | "checking" | "installing";
  /** Share of the download done, 0 to 1, while installing. */
  progress: number | null;
  /** What the last check or install said went wrong. */
  error: string | null;
  /** When the last check finished, in milliseconds. */
  checkedAt: number | null;
}

export const useUpdates = create<UpdateState>()(() => ({
  available: null,
  status: "idle",
  progress: null,
  error: null,
  checkedAt: null,
}));

/** Looks for a newer release. An automatic check offers it in the update dialog, unless the user
 * skipped that release or another dialog is open. */
export async function checkForUpdates({ automatic = false } = {}) {
  if (useUpdates.getState().status !== "idle") return;
  useUpdates.setState({ status: "checking", error: null });
  try {
    const update = await api.checkUpdate();
    useUpdates.setState({ available: update, status: "idle", checkedAt: Date.now() });
    const ui = useUi.getState();
    if (automatic && update && update.version !== ui.skippedUpdate && !ui.dialog && !isNarrow())
      ui.openDialog({ kind: "update" });
  } catch (e) {
    useUpdates.setState({ status: "idle", error: errorMessage(e), checkedAt: Date.now() });
  }
}

/** Downloads and installs the available release (its signature checked against the key built
 * into worki), then restarts worki. */
export async function installUpdate() {
  const { available, status } = useUpdates.getState();
  if (!available || status !== "idle") return;
  useUpdates.setState({ status: "installing", progress: 0, error: null });
  try {
    await api.installUpdate((progress) => useUpdates.setState({ progress }));
  } catch (e) {
    useUpdates.setState({ status: "idle", progress: null, error: errorMessage(e) });
  }
}

/** Checks for updates soon after start and then every few hours, unless turned off. */
export function useAutoUpdates() {
  const enabled = useUi((s) => s.autoUpdate);
  useEffect(() => {
    if (!enabled || !offers("check_update")) return;
    const check = () => checkForUpdates({ automatic: true });
    const first = setTimeout(check, FIRST_CHECK);
    const every = setInterval(check, CHECK_EVERY);
    return () => {
      clearTimeout(first);
      clearInterval(every);
    };
  }, [enabled]);
}
