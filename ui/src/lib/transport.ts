declare global {
  interface Window {
    __WORKI_WS__?: { url: string; token: string };
  }
}

/** Messages a command sends while it runs; pass it in the args. */
export class Channel<T> {
  readonly id = ++nextStream;
  onmessage?: (data: T) => void;
  toJSON() {
    return this.id;
  }
}

type Frame =
  | { id: number; ok?: unknown; err?: string }
  | { stream: number; data?: unknown; bytes?: string; end?: true }
  | { event: string; payload: unknown };

type Mock = (cmd: string, args: Record<string, unknown>) => unknown;

let nextStream = 0;
let nextCall = 0;
let socket: Promise<WebSocket> | undefined;
let mock: Mock | undefined;
let quitting = false;
const pending = new Map<number, { resolve: (v: unknown) => void; reject: (e: unknown) => void }>();
const streams = new Map<number, Channel<unknown>>();
const listeners = new Map<string, Set<(payload: unknown) => void>>();

const TOKEN_KEY = "worki-server-token";
const REFUSED = 4401;
const CONNECT_WAIT = 8000;
const ANSWER_WAIT = 3000;

let commands = new Set<string>();

/** Whether the backend has `cmd`. A browser's `worki-server` lacks the desktop's native ones. The
 * list comes when the socket opens, which `main.tsx` waits for before it renders. */
export const offers = (cmd: string) => !!mock || commands.has(cmd);

/** The desktop window gets its socket from Tauri; a browser connects back to the server that
 * served the page, with the token from the link `worki-server` printed. */
function server(): { url: string; token: string | null } {
  if (window.__WORKI_WS__) return window.__WORKI_WS__;
  const fromLink = tokenOf(location.href);
  if (fromLink) {
    localStorage.setItem(TOKEN_KEY, fromLink);
    history.replaceState(null, "", location.pathname + location.search);
  }
  const scheme = location.protocol === "https:" ? "wss" : "ws";
  return { url: `${scheme}://${location.host}/ws`, token: localStorage.getItem(TOKEN_KEY) };
}

function open(): Promise<WebSocket> {
  const { url, token } = server();
  const ws = new WebSocket(url);
  const late = setTimeout(() => location.reload(), CONNECT_WAIT);
  ws.onclose = (e) => {
    clearTimeout(late);
    if (e.code === REFUSED) {
      localStorage.removeItem(TOKEN_KEY);
      void shareToken(null);
      signIn();
    } else if (!quitting) setTimeout(() => location.reload(), 1000);
  };
  return new Promise((resolve, reject) => {
    ws.onerror = () => reject("worki's backend isn't reachable");
    ws.onopen = () => ws.send(JSON.stringify({ token }));
    ws.onmessage = (e) => {
      const frame = JSON.parse(e.data as string) as Frame | { commands: string[] };
      if (!("commands" in frame)) return receive(frame);
      clearTimeout(late);
      commands = new Set(frame.commands);
      if (!window.__WORKI_WS__) void shareToken(token);
      resolve(ws);
    };
  });
}

/** A page back from the background can hold a socket that died without closing, and show old
 * state on it. Any reply proves it alive, even the error for a command that doesn't exist. */
async function checkSocket() {
  const ws = await socket?.catch(() => null);
  if (document.visibilityState !== "visible" || ws?.readyState !== WebSocket.OPEN) return;
  const answered = call("ping").then(
    () => true,
    () => true,
  );
  const late = new Promise<boolean>((done) => setTimeout(() => done(false), ANSWER_WAIT));
  if (!(await Promise.race([answered, late]))) location.reload();
}

if (!window.__WORKI_WS__) document.addEventListener("visibilitychange", () => void checkSocket());

/** Hands the token to the service worker, which can't read `localStorage`, for answering from a
 * notification (`ui/public/sw.js`). */
async function shareToken(token: string | null) {
  if (!("caches" in window)) return;
  const cache = await caches.open("worki");
  await (token ? cache.put("/token", new Response(token)) : cache.delete("/token"));
}

const tokenOf = (link: string) => new URLSearchParams(link.split("#")[1] ?? "").get("token");

/** An app on an iPhone's home screen doesn't share the browser's storage, so it starts without the
 * token: the user pastes the link once more. */
function signIn() {
  document.body.innerHTML = `
    <form style="max-width:420px;margin:15vh auto;padding:0 20px;display:flex;flex-direction:column;gap:12px;font:15px system-ui">
      <b style="font-size:22px">Sign in to worki</b>
      <span>Paste the browser link from worki's settings or from worki-server. It holds the token.</span>
      <input name="link" placeholder="http://…/#token=…" autocomplete="off" autocapitalize="off"
        style="font:inherit;padding:10px;border-radius:8px;border:1px solid var(--line);background:transparent;color:inherit" />
      <span id="error" style="color:var(--removed)"></span>
      <button style="font:inherit;padding:10px;border-radius:8px;border:0;background:var(--accent);color:var(--accent-fg)">Sign in</button>
    </form>`;
  const form = document.querySelector("form")!;
  form.onsubmit = (e) => {
    e.preventDefault();
    const text = (new FormData(form).get("link") as string).trim();
    const token = text.includes("#") ? tokenOf(text) : text;
    if (!token) {
      document.getElementById("error")!.textContent = "This link has no token.";
      return;
    }
    localStorage.setItem(TOKEN_KEY, token);
    location.reload();
  };
}

function receive(frame: Frame) {
  if ("event" in frame) return emitLocally(frame.event, frame.payload);
  if ("stream" in frame) {
    const channel = streams.get(frame.stream);
    if (frame.end) streams.delete(frame.stream);
    else if (frame.bytes !== undefined) channel?.onmessage?.(Uint8Array.from(atob(frame.bytes), (c) => c.charCodeAt(0)));
    else channel?.onmessage?.(frame.data);
    return;
  }
  const call = pending.get(frame.id);
  pending.delete(frame.id);
  if (frame.err !== undefined) call?.reject(frame.err);
  else call?.resolve(frame.ok);
}

function emitLocally(event: string, payload: unknown) {
  if (event === "app-quitting") quitting = true;
  listeners.get(event)?.forEach((listener) => listener(payload));
}

export async function call<T>(cmd: string, args: Record<string, unknown> = {}): Promise<T> {
  if (mock) return JSON.parse(JSON.stringify((await mock(cmd, args)) ?? null)) as T;
  for (const value of Object.values(args)) if (value instanceof Channel) streams.set(value.id, value);
  const ws = await (socket ??= open());
  return new Promise<T>((resolve, reject) => {
    const id = ++nextCall;
    pending.set(id, { resolve: resolve as (v: unknown) => void, reject });
    ws.send(JSON.stringify({ id, cmd, args }));
  });
}

export function listen(event: string, listener: (payload: unknown) => void): () => void {
  if (!listeners.has(event)) listeners.set(event, new Set());
  listeners.get(event)!.add(listener);
  return () => listeners.get(event)?.delete(listener);
}

/** Answers calls with `handler` instead of the backend: the demo and screenshots. */
export const demo = () => !!mock;

export function mockTransport(handler: Mock) {
  mock = handler;
}

export const mockEmit = emitLocally;
