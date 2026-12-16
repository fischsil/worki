declare global {
  interface Window {
    __WORKI_WS__?: { port: number; token: string };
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

/** True in the desktop app (and the demo), false in a browser served by `worki-server`. */
export const isDesktop = () => !!window.__WORKI_WS__ || !!mock;

/** The desktop window gets its socket from Tauri; a browser connects back to the server that
 * served the page, with the token from the link `worki-server` printed. */
function server(): { url: string; token: string | null } {
  const desktop = window.__WORKI_WS__;
  if (desktop) return { url: `ws://127.0.0.1:${desktop.port}/ws`, token: desktop.token };
  const fromLink = new URLSearchParams(location.hash.slice(1)).get("token");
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
  ws.onmessage = (e) => receive(JSON.parse(e.data as string) as Frame);
  ws.onclose = (e) => {
    if (e.code === REFUSED) {
      localStorage.removeItem(TOKEN_KEY);
      document.body.textContent = "worki refused this browser. Open the link worki-server printed.";
    } else if (!quitting) setTimeout(() => location.reload(), 1000);
  };
  return new Promise((resolve, reject) => {
    ws.onerror = () => reject("worki's backend isn't reachable");
    ws.onopen = () => {
      ws.send(JSON.stringify({ token }));
      resolve(ws);
    };
  });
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
export function mockTransport(handler: Mock) {
  mock = handler;
}

export const mockEmit = emitLocally;
