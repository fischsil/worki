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

function open(): Promise<WebSocket> {
  const config = window.__WORKI_WS__;
  if (!config) return Promise.reject("worki's backend isn't reachable");
  const ws = new WebSocket(`ws://127.0.0.1:${config.port}/ws`);
  ws.onmessage = (e) => receive(JSON.parse(e.data as string) as Frame);
  ws.onclose = () => {
    if (!quitting) location.reload();
  };
  return new Promise((resolve, reject) => {
    ws.onerror = () => reject("worki's backend isn't reachable");
    ws.onopen = () => {
      ws.send(JSON.stringify({ token: config.token }));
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
