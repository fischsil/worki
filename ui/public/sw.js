// No fetch handler and no cache: worki needs its server anyway, and a cache would serve an old UI
// after an update. The worker makes the app installable and shows its notifications (ADR 0022).
self.addEventListener("install", () => self.skipWaiting());
self.addEventListener("activate", (event) => event.waitUntil(self.clients.claim()));

self.addEventListener("push", (event) => {
  const { title = "worki", body, session } = event.data?.json() ?? {};
  event.waitUntil(
    self.registration.showNotification(title, { body, tag: session, renotify: !!session, data: { session }, icon: "/icons/icon-192.png" }),
  );
});

self.addEventListener("notificationclick", (event) => {
  event.notification.close();
  const session = event.notification.data?.session;
  event.waitUntil(
    (async () => {
      const windows = await self.clients.matchAll({ type: "window", includeUncontrolled: true });
      const open = windows.find((w) => w.focused) ?? windows[0];
      if (open) {
        await open.focus();
        if (session) open.postMessage({ openSession: session });
      } else {
        await self.clients.openWindow(session ? `/?session=${encodeURIComponent(session)}` : "/");
      }
    })(),
  );
});
