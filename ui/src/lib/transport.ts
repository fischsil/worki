// Spike for ADR 0021: the UI's WebSocket to the backend.

declare global {
  interface Window {
    __WORKI_WS__?: { url: string; token: string };
  }
}

type Reply = { id: number; ok?: unknown; err?: string };

export function connect(): Promise<(cmd: string, args?: object) => Promise<unknown>> {
  const config = window.__WORKI_WS__;
  if (!config) return Promise.reject(new Error("no websocket configured"));
  const ws = new WebSocket(config.url);
  const pending = new Map<number, { resolve: (v: unknown) => void; reject: (e: Error) => void }>();
  let next = 0;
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
      resolve(
        (cmd, args) =>
          new Promise((ok, err) => {
            const id = ++next;
            pending.set(id, { resolve: ok, reject: err });
            ws.send(JSON.stringify({ id, cmd, args }));
          }),
      );
    };
  });
}
