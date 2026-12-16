import { useEffect } from "react";

import { api } from "./api";
import { useSessions } from "./queries";

/** A macOS notification, only while worki is in the background. */
export async function notify(title: string, body: string) {
  if (document.hasFocus()) return;
  await api.showNotification(title, body).catch(() => {});
}

/** Keeps the Dock badge at the number of agents waiting under Needs you. */
export function useAttention() {
  const { data: sessions = [] } = useSessions();
  const waiting = sessions.filter((s) => s.state.kind === "running" && s.activity === "waiting").length;
  useEffect(() => {
    api.setBadgeCount(waiting || null).catch(() => {});
  }, [waiting]);
}
