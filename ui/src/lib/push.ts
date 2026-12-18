import { useMutation, useQuery, useQueryClient } from "@tanstack/react-query";
import { useEffect, useState } from "react";

import { api, errorMessage, projectOfWorktree } from "./api";
import { keys, useProjects, useSessions } from "./queries";
import { useUi } from "./store";
import { demo, offers } from "./transport";

/** Whether this page can get Web Push from worki (ADR 0022): a browser, over HTTPS or localhost.
 * iOS offers it only to an app added to the Home Screen. */
export const pushSupported = () =>
  !window.__WORKI_WS__ &&
  !demo() &&
  "serviceWorker" in navigator &&
  "PushManager" in window &&
  "Notification" in window &&
  offers("subscribe_push");

async function registration() {
  const found = await navigator.serviceWorker.getRegistration();
  if (!found) throw new Error("worki's service worker isn't running in this browser. Reload the page and try again.");
  return found;
}

const currentSubscription = async () =>
  (await navigator.serviceWorker.getRegistration())?.pushManager.getSubscription() ?? null;

const fromBase64Url = (text: string) =>
  Uint8Array.from(atob(text.replace(/-/g, "+").replace(/_/g, "/")), (c) => c.charCodeAt(0));

async function enable(permission: Promise<NotificationPermission>) {
  if ((await permission) !== "granted")
    throw new Error("Notifications are blocked for worki. Allow them in the browser's or the phone's settings.");
  const { pushManager } = await registration();
  await (await pushManager.getSubscription())?.unsubscribe();
  const subscription = await pushManager.subscribe({
    userVisibleOnly: true,
    applicationServerKey: fromBase64Url(await api.pushKey()),
  });
  await api.subscribePush(subscription.toJSON());
}

async function disable() {
  const subscription = await currentSubscription();
  if (!subscription) return;
  await api.unsubscribePush(subscription.endpoint);
  await subscription.unsubscribe();
}

/** Whether this device gets notifications, and a way to change it. */
export function usePush() {
  const qc = useQueryClient();
  const supported = pushSupported();
  const { data: on = false } = useQuery({
    queryKey: keys.push,
    queryFn: async () => Notification.permission === "granted" && !!(await currentSubscription()),
    enabled: supported,
  });
  const change = useMutation({
    mutationFn: (permission: Promise<NotificationPermission> | null) => (permission ? enable(permission) : disable()),
    onSettled: () => qc.invalidateQueries({ queryKey: keys.push }),
  });
  return {
    supported,
    on,
    busy: change.isPending,
    error: change.error && errorMessage(change.error),
    // Asked right in the tap's handler: WebKit allows the prompt only during a user gesture.
    set: (next: boolean) => change.mutate(next ? Notification.requestPermission() : null),
  };
}

/** Hands this device's subscription to the backend again, which forgets it on New Link. */
export function useSyncPush() {
  useEffect(() => {
    if (!pushSupported() || Notification.permission !== "granted") return;
    currentSubscription()
      .then((subscription) => subscription && api.subscribePush(subscription.toJSON()))
      .catch(() => {});
  }, []);
}

/** Opens the session a tapped notification is about: the service worker posts its id to an open
 * page, or opens a new one with `?session=`. */
export function useOpenFromNotification() {
  const { data: sessions } = useSessions();
  const { data: projects } = useProjects();
  const [target, setTarget] = useState(() => new URLSearchParams(location.search).get("session"));

  useEffect(() => {
    if (!("serviceWorker" in navigator)) return;
    const onMessage = (e: MessageEvent) => {
      if (typeof e.data?.openSession === "string") setTarget(e.data.openSession);
    };
    navigator.serviceWorker.addEventListener("message", onMessage);
    return () => navigator.serviceWorker.removeEventListener("message", onMessage);
  }, []);

  useEffect(() => {
    if (!target || !sessions || !projects) return;
    const session = sessions.find((s) => s.id === target);
    const project = session && projectOfWorktree(projects, session.worktreePath);
    if (session && project) {
      const ui = useUi.getState();
      ui.setActiveSession(session.worktreePath, session.id);
      ui.select(project.id, session.worktreePath);
    }
    setTarget(null);
    if (location.search) history.replaceState(history.state, "", location.pathname + location.hash);
  }, [target, sessions, projects]);
}
