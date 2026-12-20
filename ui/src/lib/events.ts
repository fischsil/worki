import { listen } from "./transport";
import { useEffect, useRef } from "react";

import type { LogLine, Operation, SessionInfo } from "./api";

/** Events the backend sends, with their payloads (see `sessions::events` in src-tauri). */
export interface AppEvents {
  "session-changed": SessionInfo;
  /** A running session started waiting for the user; phones get the same as a Web Push. */
  "session-waiting": { session: string; request: string | null; title: string; body: string; answerable: boolean };
  "app-quitting": null;
  /** Settings… was chosen in the app menu. */
  "open-settings": null;
  /** An activity started or finished. */
  activity: Operation;
  /** A step or output line an activity logged. */
  "activity-log": { id: number; line: LogLine };
  /** An agent was installed into a worktree's container or sandbox. */
  "agent-installed": { projectId: string; worktreePath: string; agent: string };
  /** An agent waits for a device-code sign-in before it starts in a worktree. */
  "agent-sign-in": { worktreePath: string; id: string; agent: string; url: string; code: string };
  "agent-signed-in": { worktreePath: string };
  /** The first parts of the query keys to load again (`rpc::Data` in worki-app). */
  "data-changed": string[];
  /** The browser sign-in link while browser access is on, else null. */
  "browser-access-changed": string | null;
  /** Files dragged over or dropped on the window; `position` in physical pixels. */
  "drag-drop": { type: "enter" | "over" | "drop" | "leave"; paths: string[]; position: { x: number; y: number } | null };
}

/** Subscribes to `name` while mounted; `handler` may change between renders. */
export function useTauriEvent<K extends keyof AppEvents>(name: K, handler: (payload: AppEvents[K]) => void) {
  const latest = useRef(handler);
  latest.current = handler;
  useEffect(() => {
    return listen(name, (payload) => latest.current(payload as AppEvents[K]));
  }, [name]);
}
