// Captures one page at a phone's or a desktop's size, after it ran for some seconds in real time.
// Chrome's own --screenshot uses virtual time, where the chat sometimes never draws its messages;
// and its window can't be narrower than 500 px, so the size is set through the DevTools protocol.
// Usage: node scripts/screenshot.mjs <chrome> <profile dir> <url> <out.png> [phone|desktop]
import { spawn } from "node:child_process";
import { writeFileSync } from "node:fs";

const [chrome, profile, url, out, device = "phone"] = process.argv.slice(2);
const metrics = device === "phone"
  ? { width: 390, height: 844, deviceScaleFactor: 3, mobile: true }
  : { width: 1600, height: 1000, deviceScaleFactor: 2, mobile: false };
const browser = spawn(chrome, ["--headless=new", "--disable-gpu", "--hide-scrollbars", "--force-dark-mode",
  "--remote-debugging-port=0", "--disable-site-isolation-trials", `--user-data-dir=${profile}`, "about:blank"], { stdio: ["ignore", "ignore", "pipe"] });

const endpoint = await new Promise((resolve) => {
  let log = "";
  browser.stderr.on("data", (d) => {
    log += d;
    const m = /DevTools listening on (ws:\S+)/.exec(log);
    if (m) resolve(m[1]);
  });
});
const port = new URL(endpoint).port;
const [page] = (await (await fetch(`http://127.0.0.1:${port}/json/list`)).json()).filter((t) => t.type === "page");

const ws = new WebSocket(page.webSocketDebuggerUrl);
await new Promise((r) => ws.addEventListener("open", r));
let id = 0;
const pending = new Map();
ws.addEventListener("message", (e) => {
  const msg = JSON.parse(e.data);
  pending.get(msg.id)?.(msg.result);
});
const send = (method, params = {}) =>
  new Promise((resolve) => {
    pending.set(++id, resolve);
    ws.send(JSON.stringify({ id, method, params }));
  });

await send("Page.bringToFront");
await send("Emulation.setFocusEmulationEnabled", { enabled: true });
await send("Emulation.setDeviceMetricsOverride", metrics);
await send("Emulation.setEmulatedMedia", { features: [{ name: "prefers-color-scheme", value: "dark" }] });
await send("Page.navigate", { url });
await new Promise((r) => setTimeout(r, 8000));
if (device === "phone") await send("Runtime.evaluate", {
  expression: `for (const el of document.querySelectorAll("*")) if (el.scrollHeight > el.clientHeight + 1 && getComputedStyle(el).overflowY !== "visible") el.scrollTop = el.scrollHeight`,
});
await new Promise((r) => setTimeout(r, 500));
const { data } = await send("Page.captureScreenshot", { format: "png" });
writeFileSync(out, Buffer.from(data, "base64"));
browser.kill();
process.exit(0);
