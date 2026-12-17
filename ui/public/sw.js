// No fetch handler and no cache: worki needs its server anyway, and a cache would serve an old UI
// after an update. The worker exists so the app installs and can receive notifications later.
self.addEventListener("install", () => self.skipWaiting());
self.addEventListener("activate", (event) => event.waitUntil(self.clients.claim()));
