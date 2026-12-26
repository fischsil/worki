# 0022 — Mobile layout

Status: **Work in progress** (steps 1 to 6 implemented)

## Context

`worki-server` and browser access (ADR 0021) serve the UI to any browser, phones included. On a
375 px screen the desktop layout does not fit: the sidebar takes about 60% of the width, the
session area is clipped, and the right panel is off screen with no way to scroll to it. The CSS
has no media queries for width.

A phone has a different job than the desk. At the desk you build; on a phone you keep agents
moving, in short visits, with one hand and a weak network. In order of frequency:

1. Unblock: approve a permission, answer a question.
2. Check: what runs, what waits, what is done.
3. Steer: a short reply, or Stop.
4. Review: the diff and the test result.
5. Start: a new worktree from one prompt.
6. Ship: commit, push, PR.

Settings, environments, isolation, "Open in" and typing in a terminal are rare on a phone.

Rejected: a second app or a second UI for mobile. It would double the demo mocks and the places
to change for each command and event, and the leaf views (chat, diff) are the same on both.

## Decision

- **One UI, two shells.** Below 768 px CSS width the app uses a mobile shell; above it, the
  desktop layout stays as it is. The shell is chosen by width, never by user agent or by which
  backend serves the page. Leaf views (`ChatView`, `DiffView`, `TerminalView`, dialogs) are the
  same components, made fluid.
- **Home is an inbox, sorted by attention**, not the project tree: *Needs you* (permissions and
  questions, from sessions and job runs), *Running* (status and the last line), *To review*
  (finished, with a diff summary and the test result). A safe permission can be allowed from its
  card. Inside a section the newest state change comes first (`SessionInfo.stateSince`), so a
  request or result that just arrived is on top. The project tree moves to a Projects tab. Tabs:
  Inbox, Projects, Jobs, Workflows, New, Settings.
- **Stack navigation**: inbox → session → back. A session shows Chat, Changes and Branch as tabs
  at the top instead of side panes. The browser's history holds the stack, so the back gesture
  works.
- **Risky permissions need a hold, at every width.** The permission card shows the full command
  and a warning; Deny is one tap, Allow needs a hold of 1 s. `ui/src/lib/risk.ts` holds both
  rules: `riskOf` (a denylist of Bash commands: force push, `rm -rf`, `sudo`, deploys, …) for the
  hold, and `quickAllowable` (an allowlist: read-only tools, edits inside the worktree, Bash off
  the denylist) for answering outside the conversation, in the inbox and in notifications.
  Notifications are decided in the backend, so `crates/worki-app/src/risk.rs` holds a copy of
  both rules; the two change together.
- **Chats come first.** Their permissions are structured items, so they fit a phone. A terminal
  session is view-only by default, shown at the PTY's current size with pan, plus a key bar
  (Esc, Tab, arrows, ^C, 1–3, Enter). "Type" opens the keyboard. So an agent that can chat always
  opens as a chat on a phone, whatever "Open agents as" says (`useAgentView`); that setting shows only on
  the desktop. A restarted session keeps its kind.
- **A phone never resizes the PTY**, also while you type: it would reflow the desktop's session to
  about 40 columns. `SessionInfo.size` (`worki-pty`) reports the size the last resize set, and
  the phone draws the terminal at that size. The desktop sends a resize 150 ms after the size
  settles, so a window drag does not flood clients with `session-changed`.
- **Autofocus only with a mouse** (`canAutoFocus`, `hover: hover` and `pointer: fine`), so a
  touch screen does not open its keyboard by itself. `Input` and `Textarea` apply it.
- **Diffs** are unified, with wrapped lines (the shell's `diff-wrap` class) and one file open at
  a time. Commit sits at the bottom; push and PR are on the Branch tab.
- **Resume without loss.** A phone drops the socket on each lock. The composer's draft is kept
  in `localStorage` per session (on the desktop too), so the reload in `transport.ts` loses
  nothing. A suspended page can hold a socket that died without closing and show old state on it,
  so a browser page that comes to the foreground sends a probe call (`transport.ts`). Any reply,
  also "not found", proves the socket alive; none within 3 s reloads the page. A socket that
  doesn't connect within 8 s also reloads it. Until the socket opens, `index.html` shows a static
  "Connecting to worki…" screen in `#root`; React replaces it.
- **Attachments**: a browser `<input type=file>` opens the camera, the photos and the files. Paste
  stays. The page reads the files itself (`ui/src/lib/attachments.ts`): images and UTF-8 text up to
  512 KB. Any other file up to 10 MB, or an image the browser can't read, is uploaded when it is picked (`save_attachment`) and saved
  where the agent runs ([0011](0011-chat-over-agent-protocols.md)), so the message only names its path. It turns images over 1 MB, or of a type agents don't take (HEIC), into JPEGs of at
  most 2048 px, so photos upload fast and several fit one socket frame (16 MB). Unsent attachments
  are kept in `sessionStorage`, as the camera can take long enough to drop the socket, which
  reloads the page.
- **Notifications (later step)**: Web Push from a service worker, for *needs you* and *done*.
  It needs HTTPS (for example `tailscale serve`).
  - Android (Chrome): works in a tab; notification `actions` give Allow and Deny for safe
    commands and Open for risky ones.
  - iOS (Safari 16.4 or later): only after the user adds worki to the home screen, and as far as
    we know without notification buttons; a tap opens the sheet or the inbox.
  - A service worker cannot read `localStorage`, so the page also keeps the token in Cache
    Storage for it.

A static sketch of the screens was made during the decision; it is not in the repository.

## Plan

1. Mobile shell, inbox, stack navigation, chat and changes (tasks 1–4). No backend change.
2. Terminal: view-only without resize, key bar.
3. PWA manifest, then Web Push with Allow and Deny (done, below).
4. New worktree from the phone (done, below).
5. Commit, push and PR polish.

## Step 1 and 2 results

- `ui/src/lib/narrow.ts`: `useNarrow()`, a `max-width: 767px` media query. `App` renders
  `MobileShell` instead of the sidebar and main area when it matches.
- `ui/src/components/MobileShell.tsx`: tabs Inbox, Projects (`MobileProjects`, step 5), Jobs
  (`MobileJobs`, step 6), Workflows (`MobileWorkflows`: past and current runs with OK, Stop and
  Dismiss; workflows are written and started on a bigger screen), New (`MobileNewDialog`, step 4) and Settings (`MobileSettings`, step 6). The tab bar takes no touch gestures (`touch-action: none`), the page
  doesn't bounce, and `maximum-scale=1` stops iOS from zooming in on a focused field. Images, diagrams and HTML
  visuals zoom instead in their full view (`ZoomViewer`: pinch, drag, wheel, buttons). Every layer on top (a tab
  other than Inbox, the open worktree, a dialog, a Settings page, a zoom view) pushes a history
  entry (`useBackCloses` in `ui/src/lib/back.ts`), so the phone's Back button and back gesture close
  the top layer instead of leaving worki. A pull down from the top of the screen reloads the page (`PullToReload`), as
  the browser does where the page doesn't bounce; a scrolled list, a field and `touch-none` areas don't start it. State: `mobileTab`, `focusedJob`,
  `mobileWorktreeOpen` and `mobilePane` in the UI store, persisted, so a reload or a killed app comes back to the same page;
  an open dialog, Settings page or diff is not kept. `select()` opens the worktree on its sessions. `back.ts`
  counts on from the history entries that a reload keeps.
- Inbox: *Needs you* (waiting sessions, workflow runs the user started that wait or failed, and a
  link to job runs that need the user), *Running*,
  *To review* (idle sessions, one per worktree, with the uncommitted diff stat). A chat's plain
  permission gets Allow and Deny on its card, with the full command. `stateSince` changes when
  `activity` or `state` changes, not on other output; a reattached remote session starts at 0.
- `WorktreeView` on a phone: a Back header, Sessions / Changes / Branch tabs, one pane at a time;
  the diff replaces the file list and closes back to it. No terminal panel.
- `TerminalView` on a phone: font 10 px, PTY size, stdin off until "Type", key bar.
- Dialogs are at most the screen width less 1.5 rem.
- Checked in the demo at 375 × 812 and at 1280 × 800 (desktop unchanged). Not checked: a real
  phone, iOS Safari's keyboard over the composer, pinch zoom of the terminal.
- Attachments from the camera and photos: checked in the demo only, not on a real phone. The inbox attaches each waiting chat's stream
  to find its open permission; a field on `SessionInfo` would be cheaper. `WorktreeView` still
  holds the phone branch; a `MobileWorktree` in the shell with a `ChangesPanel` would separate
  them.
- `JobsView` on a phone: one card per job (project, name, schedule · next run · agent, last
  run), run rows that wrap, no table header.

## Step 3 results (PWA, without push)

- `ui/public/manifest.webmanifest` (standalone, start `/`). Its icons are rendered from
  the full-bleed `ui/public/icons/icon.svg` (no transparent corners: iOS fills them white; the
  mark stays in the maskable safe zone), plus `apple-touch-icon` and `theme-color` in
  `index.html`. Android keeps its system bars in standalone mode, so `theme-color` takes the
  colour of the app's header bars (`--bar`) for light and dark, and `theme.ts` follows the chosen theme. Chrome paints the navigation bar
  from the manifest's `theme_color` (dark `--bar`), read at install and on its periodic update. The server sends `.webmanifest` as
  `application/manifest+json`.
- `ui/public/sw.js` keeps the UI in the `worki-ui` cache, so a reload starts fast after a long
  pause. A page load asks the server first and takes the cached page if the server doesn't
  answer within 2 s; `/assets/` files (hashed names) and `/icons/` come from the cache first.
  A changed page empties the cache, so one update later the old build is gone. worki still
  needs its socket, so it isn't an offline app. `main.tsx` registers the worker only in a browser, not
  in the window.
- Installing: browsers that fire `beforeinstallprompt` (Chrome, Edge, Android) get an Install
  button in an Install card at the top of the phone Inbox and in Settings (step 6; General on the desktop)
  (`ui/src/lib/install.ts`); elsewhere both say how (Safari: Share › Add to Home Screen; others: the browser menu).
- Installing needs a secure context: `localhost` or HTTPS, for example `tailscale serve`. Plain
  HTTP over a Tailscale address works as a page but doesn't install.
- A home-screen app on iOS doesn't share Safari's storage, so it starts without the token. With
  no token or a refused one, `transport.ts` shows a sign-in form that takes the link or the token.
- Checked: the files and their types from the dev app, and the sign-in form. Not checked: an
  install on a real phone, and the Origin check behind `tailscale serve`, which needs the proxy to
  pass the original `Host`. The browser pane registers the worker only for its own preview
  origins, so the registration was checked on the demo server.

## Step 3 results (Web Push)

- What sends: the backend (`crates/worki-app/src/push.rs`), when a running session's `activity`
  becomes `waiting`. It owns that moment: it also emits `session-waiting` with the same title
  ("<session> is waiting") and body (the agent's attention text or the worktree), which the desktop
  app shows as its notification. No notification for *done* yet.
- Keys and subscriptions: a VAPID key in `<data dir>/push-key` (0600), made on first use; the
  browsers' `PushSubscription.toJSON()` under the `pushSubscriptions` setting, one per endpoint,
  changed one caller at a time (`update_push_subscriptions`) and written only when they change.
  A push service's 404 or 410 drops its subscription. The tray's New Link drops them all, so a
  signed-out browser stops getting them; a browser that signs in again hands its subscription back
  (`useSyncPush`).
- Commands: `push_key`, `subscribe_push`, `unsubscribe_push`. Sending uses `web-push-native`
  (RFC 8291 encryption, RFC 8292 VAPID) and `reqwest` with rustls and ring, with `Urgency: high`.
- Turning it on: Settings › Notifications (General on the desktop), per device (`ui/src/lib/push.ts`). It shows
  only where the page can subscribe: a browser, a secure context, and on iOS the installed app;
  elsewhere it says what is missing.
- `sw.js` shows each push, one per session (`tag`, with `renotify` so a repeat still alerts), also
  while a worki page is open, since iOS revokes a subscription whose pushes show nothing. A tap focuses an open page and posts the
  session id, or opens `/?session=<id>`; the page then opens that session.
- Checked: the request against a fake push service (encryption, a VAPID token that verifies, 410),
  TLS to Google's and Apple's push hosts (an ignored test), the three commands and their storage on
  a throwaway `worki-server`, and the Settings switch (the browser pane denies the permission, so
  only the refusal). Not checked: a real push on Android or iOS.
- Allow and Deny: a chat's first open request is on `SessionInfo.request` (id, tool, the command
  or file, whether it asks questions), so the backend notifies once per request, also when a
  second follows the first, and the body shows the tool and its command. A plain request that
  `risk.rs` finds safe gets Deny and Allow; questions, risky commands and terminals get none, and
  a tap opens the session. iOS shows no buttons. A button makes the worker sign in over `/ws`
  with the token the page put in Cache Storage and call `answer_chat_permission` for exactly
  that request; a request answered meanwhile, an unreachable worki or a changed link shows
  "Couldn't answer" instead. Checked: the risk rules in a test table, and the worker's answer
  routine from a page against a throwaway `worki-server` (token, error reply, wrong token). The
  buttons show on Android Chrome once the page has loaded the new worker. Not checked: an answer
  from a button reaching an agent.
- Closing: when a notified session stops waiting, the backend sends a silent push naming the
  request it notified about, and the worker closes that session's notification only if it still
  shows that request, since pushes can arrive out of order. A push that shows nothing is allowed
  only within a budget: Safari drops the subscription after a few, Firefox limits them, and
  Chrome shows its own "updated in the background" notice once the budget is spent. So silent
  pushes go only to other push services, and on an iPhone the notification stays. A tap on
  Allow or Deny closes the notification itself, so its close push then finds nothing. The
  backend forgets what it notified about when it restarts, and closing a waiting terminal tab
  sends no close. Checked on Android Chrome: the notification closes when the user answers at
  the desk.
- Not done: *done* notifications. A phone also buzzes while the user answers at the desk.

## Step 4 results (New and Remove)

- New opens `MobileNewDialog`: a new worktree or a tab in the main checkout of an
  existing project, or a new project ([0023](0023-new-projects.md)), which then opens. With no
  projects, only a new one is offered.
  The worktree form is the desktop's `NewWorktreeDialog`, which on a phone never shows the isolation,
  so the project's default applies; a toast says that the worktree is being created. A folder project offers only the tab.
- A tab takes an agent (the default one is picked) or a shell. The dialog doesn't start it: it leaves
  `pendingStart` in the UI store and opens the checkout, and `SessionArea` starts the session, so its
  progress and an agent's sign-in show there.
- Each inbox card of a worktree has a Remove button, which opens `RemoveWorktreeDialog`. A button
  rather than a swipe: it can be seen, and the horizontal swipe belongs to the phone's back gesture.
  The dialog also warns about agents at work. Main checkouts and folders have no button. A worktree
  without sessions has no card; remove it on the Projects tab.
- Checked in the demo at 375 × 812. Not checked: a real phone with its keyboard open.

## Step 5 results (Projects)

- `MobileProjects` replaces the desktop's `Sidebar` on the Projects tab: its 28 px rows, hover
  tooltips, right-click menu and drag to reorder don't work with a finger. One card per project, which
  folds; a folded one shows its number of worktrees and its most urgent state. Cards start folded, and
  the phone keeps its own fold state, apart from the sidebar's.
- A worktree's row has two lines: its branch, then in words what the sidebar shows as icons with
  tooltips (state, failed checks, uncommitted files, comments, pull request), and a Remove button.
- It leaves out *Needs you* (Inbox) and the jobs (Jobs tab); a job's worktrees are ordinary rows.
  "+" on a card opens New with that project. The order of projects is changed on the desktop.
- Both rows take their data from `useWorktreeSummary`.

## Step 6 results (Jobs and Settings)

- `MobileJobs` replaces the desktop's `JobsView` table on a phone: *Needs you*, *Scheduled* and *Paused*
  as cards. The sections replace the status filter; search shows from nine jobs on and also matches the
  project. A tap opens the job on its own screen (prompt, schedule, Run now, its runs), where a run opens
  its session; Back returns to the job. Both layouts share `jobParts.tsx`.
- `JobDialog` fills the phone's screen (`Dialog fullOnPhone`) and stacks labelled fields, the prompt
  first, instead of the desktop's sentence with chips. Model, effort and permission mode use the system's
  picker, with "Other…" for free text.
- Settings is a tab: what concerns this phone (notifications, install) first, then the pages. A page
  opens on top with Back, also from a link elsewhere in the app. "Open in" isn't listed, as it needs a
  desktop's editor. Project settings keep their own list of pages.
- Touch sizes sit in the shared controls in `ui.tsx`: `Input` and `Select`, `Switch`, `Checkbox`, `InfoTip` and
  `Button small` for rows. Layout follows the width (`max-md:`), hit size the pointer (`pointer-coarse:`).
- Checked in the demo at 375 × 812. Not checked: a real phone with its keyboard open.

## Consequences

- One codebase and one transport; the demo mocks cover both shells.
- New UI state (the tab, the open worktree) lives in zustand (ADR 0015); no new commands. The
  only backend change is `SessionInfo.size`, which a resize now reports with `session-changed`.
- The inbox can later replace or join the sidebar's *Needs you* on the desktop.
- Native-only features stay hidden in a browser through `offers(cmd)` (ADR 0021), on both shells.

## Don't break

- The desktop layout above 768 px.
- A phone never resizes a PTY.
- A risky permission is never allowed with a single tap, in the app or from a notification.
- One component per leaf view; the mobile shell does not fork `ChatView`, `DiffView` or
  `TerminalView`.
