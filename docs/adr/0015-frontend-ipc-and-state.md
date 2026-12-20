# 0015 — Frontend, IPC and state

Status: Accepted

## Context

React + Vite + Tailwind in WKWebView, xterm.js (WebGL) for terminals. Backend state changes
constantly (git, sessions); UI preferences don't.

## Decision

- **IPC conventions**: commands snake_case; JS args and Rust models camelCase
  (`serde(rename_all = "camelCase")`).
- Commands and events go over the local WebSocket of [0021](0021-websocket-api.md)
  (`ui/src/lib/transport.ts`), not Tauri IPC. `ui/src/lib/api.ts` is the **only** place that
  calls `call`; it exposes the typed `api` object.
- **Events** are typed in `AppEvents` (`ui/src/lib/events.ts`) and consumed via `useTauriEvent`.
  **Channels** (`transport.ts`) carry per-call streams (terminal bytes, logs, sign-in, dictation).
- **Backend**: `#[worki_macros::command]` on each command; `commands![…]` in
  `crates/worki-app/src/lib.rs` (backend) and `src-tauri/src/lib.rs` (desktop) lists them. Sync
  commands run in arrival order: the backend's on one thread, the desktop's on the main thread.
- **Backend state**: TanStack Query with the `keys` factory (`ui/src/lib/queries.ts`); polling for
  git status/diff/branch/PR. Activity events update the cache directly (`activities.ts`).
- **Several clients**: windows and browsers share one backend. A command that changes cached state
  names it, `#[worki_macros::command(changes(Projects, Sessions))]`; when it ends, the
  `data-changed` event makes every client load those queries again. The names (`rpc::Data`) are the
  first parts of the query keys.
- **UI-only state**: zustand with `persist` (localStorage `worki-ui`) — selection, panel sizes,
  fonts, drafts, prompts (`ui/src/lib/store.ts`).
- **Demo mode**: `ui/demo.html` + `ui/src/demo/main.tsx` fakes the backend with
  `mockTransport`; `?scene=` picks a screen. `scripts/screenshots.sh` renders README/site
  screenshots from it; `.claude/launch.json` has `ui-demo` (port 1430) to preview it.
- **Native features** (dialogs, links, Reveal, notifications, badge, window theme, updater) are
  commands in `src-tauri/src/native.rs`, wrapped by `ui/src/lib/native.ts`. App code imports no
  `@tauri-apps` package.
- **Updater**: `tauri-plugin-updater` against GitHub releases' `latest.json`; checks 10 s after
  start, then every 6 h.

## Don't break

- No `call` outside `api.ts`; no `invoke` for app commands.
- Every new command or event gets a demo mock, or screenshots and the demo break. A test checks
  that `api.ts` and `commands![…]` name the same commands.
- A command that changes state another client may show lists it in `changes(…)`.
- Don't store backend state in zustand.
