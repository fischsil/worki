import { mockEmit, mockTransport } from "../lib/transport";

import { REMOTE_CONTROL_SETTING, type RemoteControl, type RemoteControlAgent } from "../lib/api";
import {
  accountTokens,
  chatImages,
  checkout,
  DEFAULT_CLAUDE_SETTINGS,
  HOUR,
  jobRun,
  jobSpec,
  login,
  now,
  phone,
  remoteOff,
  scene,
  session,
  sessions,
  shellPrompt,
  weekdays,
  worktrees,
} from "./fixtures";
import { agentsSteps, chatEvents, claudeOptions, heroSteps, terminal } from "./chatEvents";
import { handleFixture } from "./handlers";

let dictation: ReturnType<typeof setTimeout>[] = [];
let browserLink: string | null = null;
let browserRemote = false;
let stopDictation = () => {};

let keepAwake = false;
let snapshotCleanup = "";

let agentSettings = {
  profiles: [
    { id: "claude", name: "Claude Code", command: "claude", install: null },
    { id: "codex", name: "Codex", command: "codex", install: null },
    { id: "agy", name: "Antigravity", command: "agy", install: null },
    { id: "grok", name: "Grok", command: "grok", install: null },
    { id: "opencode", name: "OpenCode", command: "opencode", install: null },
  ],
  defaultProfile: "claude",
  secrets: { global: ["GH_TOKEN"], "project:acme-web": ["STRIPE_TEST_KEY"] } as Record<string, string[]>,
  variables: { global: { NODE_ENV: "development" } } as Record<string, Record<string, string>>,
  remoteControl: false,
  codexRemoteControl: false,
  agyRemoteControl: false,
  claudeSettings: DEFAULT_CLAUDE_SETTINGS,
  accounts: [
    { id: "work", agent: "claude", email: "dev@acme.com", plan: "max", organization: "Acme" },
    { id: "side", agent: "claude", email: "me@example.com", plan: "pro", organization: null },
    { id: "c-work", agent: "codex", email: "dev@acme.com" },
    { id: "g-me", agent: "agy", email: "me@gmail.com" },
  ] as {
    id: string;
    agent: "claude" | "codex" | "agy" | "grok";
    email: string | null;
    plan?: string | null;
    organization?: string | null;
  }[],
  defaultAccounts: { claude: "work", codex: "c-work", agy: "g-me" } as Record<string, string>,
  accountChoices: { claude: { "acme-web": "side" } } as Record<string, Record<string, string | null>>,
  projectSignIn: {} as Record<string, "folder" | "token">,
};
let finishLogin: (() => void) | null = null;

function withoutVariable(scope: string, name: string) {
  const { [name]: _, ...rest } = agentSettings.variables[scope] ?? {};
  return rest;
}

function withoutSecret(scope: string, name: string) {
  return { ...agentSettings.secrets, [scope]: (agentSettings.secrets[scope] ?? []).filter((n) => n !== name) };
}

let prBase = "main";

type DemoChannel = { onmessage?: (data: number[]) => void };
let chatSettings: Record<string, string> = { model: "claude-opus-5-5", permissionMode: "default", effort: "high" };
let chatChannel: DemoChannel | null = null;
let sentMessages = 0;
let shellCount = 0;
const sendTo = (channel: DemoChannel | null, events: object[]) =>
  channel?.onmessage?.(Array.from(new TextEncoder().encode(events.map((e) => JSON.stringify(e) + "\n").join(""))));
const sendChat = (...events: object[]) => sendTo(chatChannel, events);

let jobs: any[] = [
  { id: "deps", groupId: "deps", key: "deps", projectId: "acme-web", ...jobSpec("Update dependencies", "Update outdated dependencies, run the checks and open a PR if they pass.", "claude", weekdays, { kind: "fresh", base: null }, "opus", "high"),
    enabled: true, nextRunAt: now + 18 * HOUR, worktreePath: null, createdAt: now - 30 * 24 * HOUR,
    runs: [jobRun("d1", "deps", 2 * HOUR, "waiting", "Wants to run pnpm install", login), jobRun("d2", "deps", 26 * HOUR, "done", "Opened PR #214")] },
  { id: "flaky", groupId: "flaky", key: "flaky", projectId: "acme-web", ...jobSpec("Fix flaky tests", "Find the flakiest test in CI, fix it and open a PR.", "codex", { kind: "interval", minutes: 240 }, { kind: "same" }, "gpt-5", "high", true),
    enabled: true, nextRunAt: now + 2 * HOUR, worktreePath: null, createdAt: now - 10 * 24 * HOUR,
    runs: [jobRun("f0", "flaky", 30 * 60, "failed", "The test still fails: it needs a fake clock the suite doesn't have", checkout), jobRun("f1", "flaky", 4 * HOUR, "done", "Opened PR #51"), jobRun("f2", "flaky", 8 * HOUR, "skipped", "worki was closed at run time")] },
  { id: "audit", groupId: "audit", key: "audit", projectId: "payments-api", ...jobSpec("Nightly audit", "Audit the dependencies for known vulnerabilities and report them.", "claude", { kind: "days", days: [0, 1, 2, 3, 4, 5, 6], at: "02:00" }, { kind: "main" }),
    enabled: false, nextRunAt: null, worktreePath: null, createdAt: now - 5 * 24 * HOUR,
    runs: [jobRun("a1", "audit", 15 * HOUR, "done", null)] },
  { id: "ship", groupId: "ship", key: "ship", projectId: "acme-web", ...jobSpec("Ship the next ticket", "", "", weekdays, { kind: "fresh", base: null }), workflow: "ship-ticket",
    enabled: true, nextRunAt: now + 20 * HOUR, worktreePath: null, createdAt: now - 3 * 24 * HOUR,
    runs: [jobRun("w1", "ship", 40 * 60, "waiting", "Waits for your OK", login)] },
];

function handle(cmd: string, args: Record<string, any>): unknown {
  switch (cmd) {
    case "list_jobs":
      return jobs;
    case "job_runs":
      return jobs.find((j) => j.id === args.jobId)?.runs ?? [];
    case "save_job": {
      const groupId = args.groupId ?? `job-${Date.now()}`;
      const members = jobs.filter((j) => j.groupId === args.groupId);
      const saved = (args.projectIds as string[]).map((projectId, i) => {
        const old = members.find((j) => j.projectId === projectId);
        const id = old?.id ?? (i === 0 && !args.groupId ? groupId : `${groupId}-${projectId}`);
        return { runs: [], worktreePath: null, createdAt: now, key: args.spec.name.toLowerCase().replace(/[^a-z0-9._]+/g, "-"), ...old, ...args.spec, id, groupId, projectId, enabled: args.enabled, nextRunAt: args.enabled ? now + 6 * HOUR : null };
      });
      jobs = [...jobs.filter((j) => j.groupId !== args.groupId), ...saved];
      return saved;
    }
    case "delete_job":
      jobs = jobs.filter((j) => j.id !== args.id);
      return null;
    case "set_job_enabled": {
      const job = jobs.find((j) => j.id === args.id);
      if (job) Object.assign(job, { enabled: args.enabled, nextRunAt: args.enabled ? now + 6 * HOUR : null });
      return job;
    }
    case "run_job_now": {
      const job = jobs.find((j) => j.id === args.id);
      const run = jobRun(`r${Date.now()}`, args.id, 0, "running", null);
      if (job) job.runs = [run, ...job.runs];
      return run;
    }
    case "dismiss_job_run":
      for (const job of jobs) for (const run of job.runs) if (run.id === args.id) run.seen = true;
      return null;
    case "agent_settings":
      return agentSettings;
    case "save_agent_profiles":
      agentSettings = { ...agentSettings, profiles: args.profiles, defaultProfile: args.defaultProfile };
      return null;
    case "set_remote_control":
      agentSettings = { ...agentSettings, [REMOTE_CONTROL_SETTING[args.agent as RemoteControlAgent]]: args.enabled };
      return null;
    case "set_claude_settings":
      agentSettings = { ...agentSettings, claudeSettings: args.settings };
      return null;
    case "add_account": {
      const account = { id: crypto.randomUUID(), agent: args.agent, email: null };
      agentSettings = {
        ...agentSettings,
        accounts: [...agentSettings.accounts, account],
        defaultAccounts: { [args.agent]: account.id, ...agentSettings.defaultAccounts },
      };
      return account;
    }
    case "set_default_account": {
      const account = agentSettings.accounts.find((a) => a.id === args.id)!;
      agentSettings = {
        ...agentSettings,
        defaultAccounts: { ...agentSettings.defaultAccounts, [account.agent]: account.id },
      };
      return null;
    }
    case "remove_account":
      agentSettings = { ...agentSettings, accounts: agentSettings.accounts.filter((a) => a.id !== args.id) };
      return null;
    case "obtain_account_token":
      setTimeout(
        () => args.onEvent.onmessage?.({ kind: "url", url: "https://claude.ai/oauth/authorize?code=true" }),
        800,
      );
      return new Promise<null>((resolve) => {
        finishLogin = () => {
          accountTokens.add(args.id);
          resolve(null);
        };
      });
    case "log_in_account": {
      const agent = agentSettings.accounts.find((a) => a.id === args.id)?.agent;
      const url = {
        claude: "https://claude.ai/oauth/authorize?code=true",
        codex: "https://auth.openai.com/codex/device",
        agy: "https://accounts.google.com/o/oauth2/v2/auth",
        grok: "https://accounts.x.ai/device",
      }[agent ?? "claude"];
      const device = agent === "codex" || agent === "grok";
      setTimeout(() => {
        args.onEvent.onmessage?.({ kind: "url", url });
        if (device) args.onEvent.onmessage?.({ kind: "code", code: "AB12-CD34Z" });
      }, 800);
      return new Promise((resolve) => {
        finishLogin = () => {
          const signedIn =
            agent === "claude"
              ? { email: "new@example.com", plan: "max", organization: null }
              : { email: "new@example.com" };
          agentSettings = {
            ...agentSettings,
            accounts: agentSettings.accounts.map((a) => (a.id === args.id ? { ...a, ...signedIn } : a)),
          };
          resolve(agentSettings.accounts.find((a) => a.id === args.id));
        };
        if (device) setTimeout(() => finishLogin?.(), 6000);
      });
    }
    case "enter_login_code":
      setTimeout(() => finishLogin?.(), 1000);
      return null;
    case "set_project_account": {
      const chosen = { ...(agentSettings.accountChoices[args.agent] ?? {}) };
      if (args.useDefault) delete chosen[args.projectId];
      else chosen[args.projectId] = args.accountId;
      agentSettings = {
        ...agentSettings,
        accountChoices: { ...agentSettings.accountChoices, [args.agent]: chosen },
      };
      return null;
    }
    case "set_project_sign_in": {
      const projectSignIn: Record<string, "folder" | "token"> = { ...agentSettings.projectSignIn, [args.projectId]: args.signIn };
      if (args.signIn === "folder") delete projectSignIn[args.projectId];
      agentSettings = { ...agentSettings, projectSignIn };
      return null;
    }
    case "keep_awake":
      return keepAwake;
    case "snapshot_cleanup":
      return snapshotCleanup;
    case "set_snapshot_cleanup":
      snapshotCleanup = args.script;
      return null;
    case "set_keep_awake":
      keepAwake = args.on;
      return null;
    case "browser_access":
      return browserLink;
    case "set_browser_access":
      browserLink = args.on ? "http://127.0.0.1:7340/#token=demo" : null;
      mockEmit("browser-access-changed", browserLink);
      return browserLink;
    case "browser_remote":
      return browserRemote;
    case "set_browser_remote":
      browserRemote = args.on;
      return null;
    case "set_pull_request_base":
      prBase = args.base;
      return null;
    case "pull_request":
      if (args.worktreePath === checkout)
        return { number: 42, title: "Redesign the checkout summary", url: "https://github.com/acme/web/pull/42", state: "OPEN", base: prBase, checksPassed: 3, checksFailed: 0, checksPending: 1 };
      if (args.worktreePath === worktrees["acme-web"][2].path)
        return { number: 39, title: "Fix the login race", url: "https://github.com/acme/web/pull/39", state: "MERGED", base: "main", checksPassed: 3, checksFailed: 0, checksPending: 0 };
      if (args.worktreePath === worktrees["acme-web"][3].path)
        return { number: 44, title: "Upgrade to React 19", url: "https://github.com/acme/web/pull/44", state: "OPEN", base: "main", checksPassed: 3, checksFailed: 0, checksPending: 0 };
      return null;
    case "set_variable":
      agentSettings = {
        ...agentSettings,
        secrets: withoutSecret(args.scope, args.name),
        variables: { ...agentSettings.variables, [args.scope]: { ...withoutVariable(args.scope, args.name), [args.name]: args.value } },
      };
      return null;
    case "delete_variable":
      agentSettings = { ...agentSettings, variables: { ...agentSettings.variables, [args.scope]: withoutVariable(args.scope, args.name) } };
      return null;
    case "set_secret":
      agentSettings = {
        ...agentSettings,
        secrets: { ...agentSettings.secrets, [args.scope]: [...withoutSecret(args.scope, args.name)[args.scope], args.name] },
        variables: { ...agentSettings.variables, [args.scope]: withoutVariable(args.scope, args.name) },
      };
      return null;
    case "delete_secret":
      agentSettings = { ...agentSettings, secrets: withoutSecret(args.scope, args.name) };
      return null;
    case "spawn_chat_session":
    case "spawn_session": {
      const profile = agentSettings.profiles.find((p) => p.id === args.profileId);
      const started = {
        ...session(`started-${++shellCount}`, args.worktreePath, "idle"),
        kind: cmd === "spawn_chat_session" ? "chat" : "terminal",
        profileId: args.profileId,
        title: profile?.name ?? "Shell",
        usage: [],
        createdAt: Date.now(),
      };
      sessions.push(started as unknown as (typeof sessions)[number]);
      return started;
    }
    case "spawn_worktree_shell": {
      const shell = {
        ...session(`panel-shell-${++shellCount}`, args.worktreePath, "idle"),
        profileId: null,
        title: "Terminal",
        runAs: null,
        panel: true,
        usage: [],
        createdAt: Date.now(),
      };
      sessions.push(shell as unknown as (typeof sessions)[number]);
      return shell;
    }
    case "attach_session": {
      const channel = args.onData;
      if (args.id.startsWith("panel-shell"))
        setTimeout(() => channel.onmessage?.(Array.from(new TextEncoder().encode(shellPrompt))), 50);
      if (args.id === "s1") setTimeout(() => channel.onmessage?.(Array.from(new TextEncoder().encode(terminal))), 50);
      if (args.id === "s5") {
        chatChannel = channel;
        const hero = [
          ...chatEvents.slice(0, 1),
          ...heroSteps.flatMap(([ago, events]) => events.map((e) => ({ ...e, at: Date.now() - ago * 1000 }))),
        ];
        const agents = [
          ...chatEvents.slice(0, 1),
          ...agentsSteps.flatMap(([ago, events]) => events.map((e) => ({ ...e, at: Date.now() - ago * 1000 }))),
        ];
        setTimeout(() => sendTo(channel, scene === "hero" ? hero : scene === "agents" ? agents : chatEvents), 500);
      }
      return 1;
    }
    case "start_dictation": {
      const words = "Also hide the shipping row when the cart is empty".split(" ");
      dictation = words.map((_, i) =>
        setTimeout(() => args.onEvent.onmessage?.({ type: "text", text: words.slice(0, i + 1).join(" "), done: false }), 300 * (i + 1)),
      );
      stopDictation = () => args.onEvent.onmessage?.({ type: "text", text: `${words.join(" ")}.`, done: true });
      return null;
    }
    case "stop_dictation":
      dictation.forEach(clearTimeout);
      setTimeout(stopDictation, 200);
      return null;
    case "cancel_dictation":
      dictation.forEach(clearTimeout);
      return null;
    case "send_chat_message": {
      const id = `m${++sentMessages}`;
      sendChat(
        { type: "user", id, text: args.text, attachments: (args.attachments ?? []).map((a: { path?: string; name?: string; mediaType?: string; data?: string }) => ({
          name: a.name ?? a.path?.split("/").pop(),
          image: a.data ? chatImages.push(`data:${a.mediaType};base64,${a.data}`) - 1 : null,
        })) },
        { type: "userRead", id },
      );
      const s = sessions.find((s) => s.id === args.id);
      const setActivity = (activity: string) =>
        s &&
        Promise.resolve().then(() => {
          Object.assign(s, { activity, attention: null });
          mockEmit("session-changed", structuredClone(s));
        });
      setActivity("working");
      let i = 0;
      const words = "Sure — I'll take care of that next.".split(" ");
      const tick = () => {
        if (i < words.length) {
          sendChat({ type: "textDelta", id: `r${now}`, parent: null, text: (i ? " " : "") + words[i++] });
          setTimeout(tick, 120);
        } else {
          sendChat({ type: "turnEnded", ok: true, interrupted: false, error: null });
          setActivity("idle");
        }
      };
      setTimeout(tick, 2500);
      return null;
    }
    case "answer_chat_permission": {
      const allowed = args.answer.kind !== "deny";
      sendChat({ type: "permissionResolved", requestId: args.requestId, allowed });
      if (allowed)
        sendChat(
          { type: "toolCall", id: "t3", name: "Bash", parent: null, input: { command: "pnpm vitest run src/checkout", description: "Run the checkout tests" } },
          { type: "toolResult", id: "t3", parent: null, isError: false, output: " ✓ src/checkout/Summary.test.tsx (10 tests) 431ms\n Test Files  1 passed (1)" },
          { type: "text", id: "m3:0", parent: null, text: "All 10 checkout tests pass." },
          { type: "turnEnded", ok: true, interrupted: false, error: null },
          { type: "suggestion", text: "Commit the empty cart fix" },
        );
      const s = sessions.find((s) => s.id === args.id);
      if (allowed && s)
        Promise.resolve().then(() => {
          Object.assign(s, { activity: "idle", attention: null });
          mockEmit("session-changed", structuredClone(s));
        });
      return null;
    }
    case "change_chat_setting": {
      if (args.setting.kind === "remoteControl" || args.setting.kind === "remotePairing") {
        const s = sessions.find((s) => s.id === args.id)!;
        const pairing = s.profileId === "codex";
        const report = (remoteControl: Partial<RemoteControl>) =>
          Promise.resolve().then(() => {
            s.agent = { ...s.agent, remoteControl: { ...remoteOff, pairing, ...remoteControl } } as typeof s.agent;
            mockEmit("session-changed", structuredClone(s));
          });
        if (args.setting.kind === "remotePairing")
          report({ state: "connected", pairingCode: "ABCD-EFGH", pairingExpires: Date.now() / 1000 + 300 });
        else if (!args.setting.value) report({});
        else {
          report({ state: "connecting" });
          setTimeout(
            () => report({ state: "connected", url: pairing ? null : "https://claude.ai/code/session_demo" }),
            1200,
          );
        }
        return null;
      }
      const resolved: Record<string, string> = { default: "claude-opus-5-5", opus: "claude-opus-5-5", sonnet: "claude-sonnet-5-5", haiku: "claude-haiku-5-5" };
      chatSettings = {
        ...chatSettings,
        ...(args.setting.kind === "model" ? { model: resolved[args.setting.value] } : { [args.setting.kind]: args.setting.value }),
      };
      sendChat({ type: "session", ...chatSettings });
      return null;
    }
    case "stop_chat_tasks":
      sendChat({ type: "backgroundTasks", tasks: [] });
      return null;
    case "interrupt_chat":
      sendChat({ type: "notice", text: "Request interrupted by user" }, { type: "turnEnded", ok: false, interrupted: true, error: null });
      return null;
    default:
      return handleFixture(cmd, args);
  }
}

mockTransport((cmd, args) => handle(cmd, args as Record<string, any>));

const ui = {
  selectedProjectId: new URLSearchParams(location.search).get("project") ?? "acme-web",
  selectedWorktreePath: new URLSearchParams(location.search).has("project") ? null : checkout,
  collapsed: {},
  showChanges: scene === "main" || scene === "branch",
  showTerminal: scene === "panel",
  changesScope: scene === "branch" ? "branch" : "uncommitted",
  panelWidths: { sidebar: 256, diff: 520, changes: 320 },
  theme: "dark",
  rounded: true,
  terminalFontSize: 13,
  reopenSessions: true,
  agentView: "chat",
  activeSession: { [checkout]: scene === "chat" || scene === "hero" || scene === "agents" ? "s5" : "s1" },
  agentOptions: { claude: claudeOptions },
};
localStorage.setItem("worki-ui", JSON.stringify({ state: ui, version: 0 }));
localStorage.removeItem("worki-review");

await import("../main");

const { useUi } = await import("../lib/store");
const clickOnce = (find: () => HTMLElement | null | undefined) => {
  const element = find();
  if (element) element.click();
  else setTimeout(clickOnce, 100, find);
};
if (scene === "settings") useUi.getState().openDialog({ kind: "settings", tab: "isolation" });
if (scene === "jobs") {
  if (phone) useUi.getState().setMobileTab("jobs");
  else useUi.getState().openJobs("flaky");
}
if (scene === "workflows") {
  if (phone) useUi.getState().setMobileTab("workflows");
  else {
    useUi.getState().editWorkflow("ship-ticket");
    clickOnce(() => document.querySelector<HTMLElement>('[data-step="1"]'));
  }
}
if (scene === "experts") useUi.getState().openPage("experts");
if (phone && scene === "chat") {
  const open = () => {
    if (document.querySelector("nav")) useUi.getState().select("acme-web", checkout);
    else setTimeout(open, 100);
  };
  open();
}
if (scene === "job") useUi.getState().openDialog({ kind: "job", jobId: null, projectId: "acme-web" });
if (scene === "accounts") {
  useUi.getState().openDialog({ kind: "settings", tab: "agents" });
  clickOnce(() => [...document.querySelectorAll("button")].find((b) => b.textContent?.includes("2 accounts")));
}
if (scene === "git") {
  useUi.getState().openDialog({ kind: "settings", tab: "agents" });
  setTimeout(
    () => document.querySelector('section[aria-label="Commit messages and pull requests"]')?.scrollIntoView({ block: "start" }),
    500,
  );
}
if (scene === "activity") {
  clickOnce(() => [...document.querySelectorAll("button")].find((b) => b.title.startsWith("Start Claude Code")));
}
if (scene === "agents") {
  const still = document.createElement("style");
  still.textContent = "*, *::before, *::after { transition: none !important; }";
  document.head.append(still);
  const rows = () =>
    [...document.querySelectorAll("button")].filter(
      (b) => b.textContent?.includes("empty-cart change") || b.textContent?.includes("Write Playwright tests"),
    );
  setInterval(() => {
    for (const row of rows()) if (row.parentElement?.childElementCount === 1) row.click();
  }, 300);
}
if (scene === "isolation") {
  const open = () => {
    const badge = [...document.querySelectorAll("button")].find((b) => b.title.includes("click to change"));
    if (badge) badge.click();
    else setTimeout(open, 100);
  };
  open();
}
