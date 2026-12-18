// No fetch handler and no cache: worki needs its server anyway, and a cache would serve an old UI
// after an update. The worker makes the app installable and shows its notifications (ADR 0022).
self.addEventListener("install", () => self.skipWaiting());
self.addEventListener("activate", (event) => event.waitUntil(self.clients.claim()));

const ICON = "/icons/icon-192.png";
const ANSWERS = [
  { action: "deny", title: "Deny" },
  { action: "allow", title: "Allow" },
];

self.addEventListener("push", (event) => {
  const { title = "worki", body, session, request, answerable, close } = event.data?.json() ?? {};
  if (close !== undefined) {
    event.waitUntil(closeShown(session, close));
    return;
  }
  event.waitUntil(
    self.registration.showNotification(title, {
      body,
      tag: session,
      renotify: !!session,
      data: { session, request },
      actions: answerable ? ANSWERS : [],
      icon: ICON,
    }),
  );
});

self.addEventListener("notificationclick", (event) => {
  event.notification.close();
  const { session, request } = event.notification.data ?? {};
  if (event.action === "allow" || event.action === "deny") {
    event.waitUntil(
      answer(session, request, event.action).catch((e) =>
        self.registration.showNotification("Couldn't answer", {
          body: `${e.message} Tap to open worki.`,
          tag: session,
          data: { session },
          icon: ICON,
        }),
      ),
    );
    return;
  }
  event.waitUntil(open(session));
});

/** Closes the session's notification only if it still shows `request`: pushes can arrive out of
 * order, after the notification for the session's next request. */
async function closeShown(session, request) {
  const shown = await self.registration.getNotifications({ tag: session });
  for (const n of shown) if ((n.data?.request ?? null) === request) n.close();
}

async function open(session) {
  const windows = await self.clients.matchAll({ type: "window", includeUncontrolled: true });
  const page = windows.find((w) => w.focused) ?? windows[0];
  if (page) {
    await page.focus();
    if (session) page.postMessage({ openSession: session });
  } else {
    await self.clients.openWindow(session ? `/?session=${encodeURIComponent(session)}` : "/");
  }
}

/** Answers exactly the request the notification showed, over the app's own socket. */
async function answer(session, request, action) {
  const stored = await (await caches.open("worki")).match("/token");
  if (!stored) throw new Error("worki isn't signed in here.");
  const token = await stored.text();
  const socket = new WebSocket(`${self.location.origin.replace(/^http/, "ws")}/ws`);
  const args = {
    id: session,
    requestId: request,
    answer: action === "allow" ? { kind: "allow" } : { kind: "deny", message: null },
  };
  try {
    await new Promise((done, fail) => {
      socket.onopen = () => socket.send(JSON.stringify({ token }));
      socket.onerror = () => fail(new Error("worki isn't reachable."));
      socket.onclose = (e) => fail(new Error(e.code === 4401 ? "worki's sign-in link changed." : "worki closed the connection."));
      socket.onmessage = (e) => {
        const frame = JSON.parse(e.data);
        if (frame.commands) socket.send(JSON.stringify({ id: 1, cmd: "answer_chat_permission", args }));
        else if (frame.id === 1) (frame.err === undefined ? done() : fail(new Error(`${frame.err}.`)));
      };
    });
  } finally {
    socket.close();
  }
}
