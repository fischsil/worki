# 0015 — Frontend, IPC and state

Status: Accepted

## Context

React + Vite + Tailwind in WKWebView, xterm.js (WebGL) for terminals. Backend state changes
constantly (git, sessions); UI preferences don't.

## Decision

- **IPC conventions**: commands snake_case; JS args and Rust models camelCase
  (`serde(rename_all = "camelCase")`).
- `ui/src/lib/api.ts` is the **only** place that calls `invoke`; it exposes the typed `api` object.
- **Events** are typed in `AppEvents` (`ui/src/lib/events.ts`) and consumed via `useTauriEvent`.
  **Channels** carry per-call streams (terminal bytes, logs, sign-in, dictation).
- **Backend state**: TanStack Query with the `keys` factory (`ui/src/lib/queries.ts`); polling for
  git status/diff/branch/PR. Activity events update the cache directly (`activities.ts`).
- **UI-only state**: zustand with `persist` (localStorage `worki-ui`) — selection, panel sizes,
  fonts, drafts, prompts (`ui/src/lib/store.ts`).
- **Demo mode**: `ui/demo.html` + `ui/src/demo/main.tsx` fakes the backend with
  `mockIPC`/`mockWindows`; `?scene=` picks a screen. `scripts/screenshots.sh` renders README/site
  screenshots from it; `.claude/launch.json` has `ui-demo` (port 1430) to preview it.
- **Updater**: `tauri-plugin-updater` against GitHub releases' `latest.json`; checks 10 s after
  start, then every 6 h.

## Don't break

- No `invoke` outside `api.ts`.
- Every new command or event gets a demo mock, or screenshots and the demo break.
- Don't store backend state in zustand.
