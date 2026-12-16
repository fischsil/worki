declare global {
  interface Window {
    __WORKI_WS__?: { port: number; token: string };
  }
}

type Reply = { id: number; ok?: unknown; err?: string };

const pending = new Map<number, { resolve: (v: unknown) => void; reject: (e: Error) => void }>();
let next = 0;
let socket: Promise<WebSocket> | undefined;

function open(): Promise<WebSocket> {
  const config = window.__WORKI_WS__;
  if (!config) return Promise.reject(new Error("no websocket configured"));
  const ws = new WebSocket(`ws://127.0.0.1:${config.port}/ws`);
  ws.onmessage = (e) => {
    const reply = JSON.parse(e.data as string) as Reply;
    const call = pending.get(reply.id);
    pending.delete(reply.id);
    if (reply.err !== undefined) call?.reject(new Error(reply.err));
    else call?.resolve(reply.ok);
  };
  return new Promise((resolve, reject) => {
    ws.onerror = () => reject(new Error("websocket failed"));
    ws.onopen = () => {
      ws.send(JSON.stringify({ token: config.token }));
      resolve(ws);
    };
  });
}

export async function call<T>(cmd: string, args?: object): Promise<T> {
  const ws = await (socket ??= open());
  return new Promise((resolve, reject) => {
    const id = ++next;
    pending.set(id, { resolve: resolve as (v: unknown) => void, reject });
    ws.send(JSON.stringify({ id, cmd, args }));
  });
}
