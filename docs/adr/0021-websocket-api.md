# 0021 — One WebSocket API for the UI

Status: Proposed (plan; nothing implemented)

## Context

The UI reaches the backend only through Tauri IPC (123 commands, 11 events, 7 `Channel`s and the
JS plugins). So it runs only in the Tauri window, and Tauri on Linux needs a display. We want the
same UI in a browser, served by worki on a server, without a display.

Rejected: remote desktop (needs a display), tauri-remote-ui (AGPL, no `Channel`s, needs a
display), two transports side by side (every command twice).

## Decision

- **`crates/worki-app`** (no `tauri` dependency): the command bodies from `src-tauri`, one `App`
  struct and a WebSocket server.
- **`src-tauri`**: starts the server on `127.0.0.1:<random port>` and opens the window with the
  port and a token for this launch. Nothing else connects to it.
- **`worki-server`**: the same server without a window, for a Linux host. It serves the built UI
  and `/ws` on `127.0.0.1`; reach it through an SSH tunnel or a VPN.

### Backend

- `App` holds what `AppState` and `app.manage` hold today. `State`, `AppHandle` and
  `app.state::<T>()` become `&App`; `app.emit` becomes `app.emit` on a broadcast channel; tokio
  replaces `tauri::async_runtime`.
- `#[command]` (small proc macro) reads the parameters from the camelCase args, as
  `#[tauri::command]` does. Command names, args, results and errors stay as they are.
- Every call runs in its own task; sync bodies in `spawn_blocking`.

### Protocol

JSON text frames on one WebSocket per tab:

- `{ id, cmd, args }` → `{ id, ok }` or `{ id, err }`
- `{ event, payload }` for events
- `{ stream, data }` / `{ stream, end }` for what `Channel`s carry today; the client passes a
  stream id where it passes a `Channel` now. Terminal bytes are base64.

The first frame is `{ token }`; the server also checks `Origin`. A connection whose send queue
fills up is closed. On any reconnect the UI refetches its queries and attaches its terminals
and chats again; the 4 MiB replay buffer fills them in.

### Native features

- No per-connection roles: what a backend can do depends on where it runs. After sign-in the
  server sends `{ commands }`, the names its dispatch answers. The UI's `offers(cmd)` reads it and
  hides or replaces the rest; no code asks which shell it runs in.
- Desktop: dialogs (confirm, message, open, save), opening links, Reveal in Finder, notifications,
  the Dock badge, the window theme and the updater are commands in `src-tauri/src/native.rs`
  that use the plugins' Rust APIs. Drag-and-drop paths come from the window's `DragDrop` event as
  the `drag-drop` event. `ui/src/lib/native.ts` keeps the plugins' function names.
- Server: none of these. Projects are added by typing their path. Attachments by paste, or picked
  with the browser's file input ([0022](0022-mobile-layout.md)).
  Confirm and message dialogs are the browser's `confirm` and `alert`. Dictation is hidden.
- "Open in" in a browser opens editor links that connect over SSH
  (`vscode://vscode-remote/ssh-remote+<host><path>`, Cursor the same). The SSH host and the
  editor are kept in the browser, because only that computer knows its SSH config. Copy path and
  copy SSH command cover other apps.
- App code imports no `@tauri-apps` package. Tauri's drag-region script still uses its own IPC.

### Process

- The backend restores sessions itself at start.
- A lock file allows one backend per data folder. Debug builds have their own folder
  ([0008](0008-persistence.md)).
- `worki-server` runs `stop_everything` on SIGTERM.

## Plan

1. **Spike**: `ws://127.0.0.1` from the window on macOS and Linux, the init script, dictation off
   the main thread.
2. **Move and switch**: `worki-app`, `#[command]`, the server, `transport.ts`; delete all
   `#[tauri::command]`s in the same change. The demo gets a mock transport.
3. **Native features** as commands; remove the JS plugins.
4. **`worki-server`** binary.

## Spike results (step 1)

Branch `websocket-api-spike`: `crates/worki-app/src/ws.rs` and `ui/src/lib/transport.ts`.

- **macOS (WKWebView): works.** The bundled app's page (`tauri://localhost`) opens
  `ws://127.0.0.1:<port>/ws`, signs in with the token from a plugin `js_init_script`, and calls
  `ping` and `list_projects`. Binding the listener before the Tauri builder gives the port for the
  script, so the window can stay in `tauri.conf.json`.
- **Refusals work.** Another `Origin` gets 403 at the upgrade; a wrong token closes the socket.
- **Dictation**: by reading the code, not by a test. The objects are marked usable from any
  thread, and speech results come on the main queue, which the app runs. So a worker thread can
  start it. Still needs one manual check with the microphone.
- **`tauri dev` works.** A debug build loads the Vite dev server and connects from
  `http://localhost:1420`, which debug builds allow by reading `devUrl` from the config.
- **The server takes a dispatch function** and has no Tauri types, so it can move into
  `worki-app` as it is. Each call runs in its own task.
- **Not checked**: Linux (WebKitGTK).

## Step 2 results

- All commands, events and streams use the WebSocket; `generate_handler!` and
  `#[tauri::command]` are gone. Tauri IPC is left only for Tauri's JS plugins (step 3).
- Kept in `src-tauri` for now; `ws.rs` has no Tauri types, so the move to `worki-app` is a move.
- `#[worki_macros::command]` and `commands![…]` (crate `worki-macros`) replace Tauri's macros.
  Sync commands run on the main thread, as Tauri ran them.
- Terminal bytes are base64 in `{ stream, bytes }`. A stream ends with `{ stream, end }` when
  the backend drops it.
- A full send queue or a lagging event subscriber closes the connection; the UI reloads (unless
  the app is quitting), which refetches and attaches again.
- Errors reach the UI as the same strings as before.

## Step 3 results

- The `@tauri-apps/api` and `@tauri-apps/plugin-*` JS packages are gone; only `@tauri-apps/cli`
  builds the app. `capabilities/default.json` keeps `core:default` and window dragging.
- `tauri-plugin-process` is gone: `install_update` restarts with `AppHandle::restart`.
- Dialogs stay native (Rust dialog API on a blocking thread), not in-app modals.

## Step 4 results

- `crates/worki-app` (no Tauri) holds the backend: commands, state, the runtime, logging, the
  WebSocket server. Its `App` stands in for `AppHandle` (`state::<T>()`, `emit`). Its sync
  commands run on one thread, in arrival order.
- `src-tauri` (lib `worki_desktop`) keeps the window, menu, native commands, dictation and the
  openers in its own `commands![]`. Its dispatch sends other names to `worki_app::dispatch`. Its
  sync commands run on the main thread. It hands worki-app's tokio runtime to Tauri.
- `worki-macros` emits only `crate::rpc::{Ctx, Conn, Reply, Stream, run_sync, prelude}`; each
  crate defines them.
- `worki-server [--listen 127.0.0.1:7340]` serves the built UI and `/ws` on one port. Release
  builds embed `ui/dist` (`rust-embed`), so run `pnpm build` first; debug builds read it from
  disk. The socket accepts only same-origin pages (`Origin` = scheme + `Host`). The token stays in
  `<data dir>/server-token` (0600); the server prints `http://…/#token=…`. The UI keeps the token
  in `localStorage` and removes it from the URL. A wrong token closes with code 4401, and the UI
  shows a message instead of reloading.
- In a browser, `ask`/`message` use `confirm`/`alert`, links open a tab, the folder picker is a
  path prompt, and file pickers, Reveal, badge, theme, notifications and updates do nothing.
- Both shells lock `<data dir>/backend.lock`; the second one refuses to start.
- **Browser access in the desktop app** (Settings › General, off by default, stored as
  `browserAccess`): a second listener on `127.0.0.1:7340`, the same address and token file as
  `worki-server`, serves the UI from Tauri's assets. It answers only `worki-app`'s commands, so a
  browser never opens dialogs or apps on the Mac, and it shares the window's live sessions.
  Turning it off drops the listener and its connections.
- **In debug builds** browser access reads `ui/dist` from disk on each request, because the window
  loads Vite's dev server and a browser elsewhere can't. `start_dev.sh` runs `vite build --watch`
  beside `tauri dev` to keep it current; a reload in the browser shows a UI change.
- **Remote connections** (a second checkbox, stored as `browserRemote`, off by default): browser
  access listens on `0.0.0.0:7340` instead, so other computers reach it, for example over
  Tailscale. The link names `127.0.0.1`; the tray's Copy Link asks the Tailscale CLI instead
  (`tray/tailscale.rs`) and copies the `tailscale serve` HTTPS address that proxies to worki, else,
  with remote connections on, `http://<Tailscale name>:7340`. Plain HTTP: only over an encrypted network. Changing it restarts the listener. A dev build uses port 7341 instead
  of 7340, so it runs next to the installed app.
- **Installable page**: the browser UI is a PWA (manifest, a service worker that caches the UI) and
  shows a sign-in form when it has no working token; see [0022](0022-mobile-layout.md), step 3.
- **Tray icon** (`src-tauri/src/tray`): Show worki, Browser Access, Allow Remote Connections, a
  status line, Open in Browser, Copy Link, New Link, Quit. New Link deletes the token file and
  restarts the listener, which drops every connection: old links and signed-in browsers stop working, and their notification subscriptions are dropped. The status line says who may connect (this
  computer only, or other computers too) and which browsers are connected (`ws::Clients`, updated
  as they sign in and leave). On macOS and Windows the tray is where browser access is set;
  Settings shows it only on Linux, where some desktops show no tray icon and no clipboard tool is
  sure to exist (so the Linux tray has no Copy Link). On
  macOS and Windows, closing the window hides it and worki keeps running, so browser access stays
  up; the Dock icon or the tray brings the window back. Quit shows the window while sessions end.
- The server runs `stop_everything` on SIGTERM and Ctrl-C.
- Checked in a browser: add a repo, terminal input and output, a shell session's start and exit,
  token and origin refusal, MIME types, `..` refusal, the lock. Not checked: Linux, TLS behind a
  proxy, agents and chats in the browser.

## Consequences

- One API for desktop and browser.
- The desktop app listens on a local port: the token and the `Origin` check are required.
- Secrets on a headless Linux host still need an unlocked keyring ([0005](0005-secrets.md)).

## Don't break

- One transport for app commands.
- A slow client never blocks a session's output.
- `worki-server` does not depend on `tauri`.
- Every command and event keeps a demo mock.
