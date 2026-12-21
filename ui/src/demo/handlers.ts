import { slug } from "../lib/text";
import { nextRun } from "./schedule";

import {
  accountTokens,
  activities,
  apps,
  chatImages,
  check,
  checkout,
  clean,
  commits,
  DEFAULT_CLAUDE_SETTINGS,
  diff,
  file,
  isolation,
  login,
  project,
  projectEnvironments,
  projects,
  scene,
  sessions,
  snippetStops,
  status,
  worktrees,
} from "./fixtures";

const WORKI = "/Users/dev/worki";

export function handleFixture(cmd: string, args: Record<string, any>): unknown {
  switch (cmd) {
    case "list_projects":
      return projects;
    case "next_job_run":
      return nextRun(args.schedule, Date.now() / 1000);
    case "reorder_projects":
      projects.sort((a, b) => args.ids.indexOf(a.id) - args.ids.indexOf(b.id));
      return null;
    case "update_project": {
      const project = projects.find((p) => p.id === args.id);
      if (project) Object.assign(project, args.patch);
      return project;
    }
    case "create_project": {
      const folder = slug(args.name);
      const created = {
        ...project(folder, `${WORKI}/${folder}`),
        name: args.name.trim(),
      };
      if (projects.some((p) => p.id === created.id))
        throw `path already exists: ${created.repoPath}`;
      projects.push(created);
      worktrees[created.id] = [
        { ...worktrees["acme-web"][0], path: created.repoPath, branch: "main" },
      ];
      return created;
    }
    case "project_files": {
      const folder = projects.find((p) => p.id === args.id)?.repoPath;
      if (!folder?.startsWith(WORKI)) return null;
      return {
        folder,
        worktrees: worktrees[args.id]
          .filter((w) => !w.isMain)
          .map((w) => w.path),
      };
    }
    case "remove_project":
      projects.splice(
        projects.findIndex((p) => p.id === args.id),
        1,
      );
      return null;
    case "list_worktrees":
      return worktrees[args.projectId] ?? [];
    case "create_worktree": {
      const { name, base } = args.req;
      const worktree = {
        ...worktrees[args.projectId][0],
        path: `${WORKI}/worktrees/${args.projectId}/${slug(name)}`,
        branch: name,
        base,
        isMain: false,
      };
      worktrees[args.projectId] = [...worktrees[args.projectId], worktree];
      return new Promise((resolve) =>
        setTimeout(() => resolve({ worktree, setupError: null }), 800),
      );
    }
    case "remove_worktree":
      worktrees[args.projectId] = worktrees[args.projectId].filter(
        (w) => w.path !== args.req.path,
      );
      for (let i = sessions.length - 1; i >= 0; i--)
        if (sessions[i].worktreePath === args.req.path) sessions.splice(i, 1);
      return null;
    case "worktree_status":
      return status[args.path] ?? clean;
    case "list_sessions":
      return sessions;
    case "cancel_login":
      return null;
    case "built_in_agents":
      return [
        {
          executable: "claude",
          title: "Claude Code",
          canChat: true,
          skipPermissions: "--dangerously-skip-permissions",
          provider: null,
          hasAccounts: true,
        },
        {
          executable: "codex",
          title: "Codex",
          canChat: true,
          skipPermissions: "--dangerously-bypass-approvals-and-sandbox",
          provider: "ChatGPT",
          hasAccounts: true,
        },
        {
          executable: "agy",
          title: "Antigravity",
          canChat: true,
          skipPermissions: "--dangerously-skip-permissions",
          provider: "Google",
          hasAccounts: true,
        },
        {
          executable: "grok",
          title: "Grok",
          canChat: true,
          skipPermissions: "--always-approve",
          provider: "xAI",
          hasAccounts: true,
        },
        {
          executable: "opencode",
          title: "OpenCode",
          canChat: true,
          skipPermissions: "--dangerously-skip-permissions",
          provider: null,
          hasAccounts: false,
        },
      ];
    case "project_agent_dir":
      return `/Users/dev/Library/Application Support/worki/projects/${args.projectId}/${args.agent}`;
    case "project_environment":
      return (
        projectEnvironments[args.projectId] ?? {
          sharedFolder: false,
          claudeFiles: "project",
          delegation: { kind: "none" },
        }
      );
    case "set_project_environment":
      projectEnvironments[args.projectId] = args.environment;
      return null;
    case "project_shared_dir":
      return `/Users/dev/Library/Application Support/worki/projects/${args.projectId}/shared`;
    case "account_token_set":
      return accountTokens.has(args.accountId);
    case "set_account_token":
      if (args.token) accountTokens.add(args.accountId);
      else accountTokens.delete(args.accountId);
      return null;
    case "activities":
      return activities;
    case "push_key":
      return "BDemoPushKey";
    case "subscribe_push":
    case "unsubscribe_push":
      return null;
    case "default_claude_settings":
      return DEFAULT_CLAUDE_SETTINGS;
    case "host_claude_settings":
      return {
        model: "sonnet",
        theme: "auto",
        enabledPlugins: { "egm@egm": true },
        permissions: { defaultMode: "auto" },
      };
    case "isolation_settings":
      return { default: isolation, stopOnQuit: false };
    case "worktree_isolation":
      return { choice: { kind: "inherit" }, effective: isolation };
    case "opener_settings":
      return { apps, defaultApp: "vscode" };
    case "app_icon":
      return null;
    case "compare_base":
      return args.base;
    case "retarget_branch":
      for (const [id, list] of Object.entries(worktrees))
        worktrees[id] = list.map((w) =>
          w.path === args.worktreePath ? { ...w, base: args.base } : w,
        );
      return null;
    case "branch_changes":
      return {
        base: args.base,
        files: [
          file("src/checkout/Summary.tsx", "M ", 12, 5),
          file("src/checkout/LineItem.tsx", "M ", 41, 17),
          file("src/checkout/summary.css", "A ", 38),
          file("src/checkout/Summary.test.tsx", "M ", 51, 15),
        ],
        insertions: 142,
        deletions: 37,
        commits: 3,
        behind: 2,
      };
    case "branch_log":
      return args.worktreePath === checkout
        ? commits
        : args.worktreePath === login
          ? commits.slice(-1)
          : [];
    case "snapshots":
      return [
        {
          engine: "dockerSandbox",
          name: "worki-acme-web:20261104-1012",
          created: 1793783520,
          size: 4_020_000_000,
          usedBy: ["acme-web"],
        },
        {
          engine: "dockerSandbox",
          name: "worki-acme-web:20261020-0931",
          created: 1792488660,
          size: 3_610_000_000,
          usedBy: [],
        },
        {
          engine: "docker",
          name: "worki-payments-api:20261101-1630",
          created: 1793547000,
          size: 1_240_000_000,
          usedBy: ["payments-api › feat-refund-webhooks"],
        },
      ];
    case "delete_snapshot":
      return null;
    case "draft_commits": {
      const files = (args as { files: string[] }).files;
      const split = files.length > 1;
      return new Promise((resolve) =>
        setTimeout(
          () =>
            resolve(
              split
                ? [
                    {
                      message: "Serialize session refreshes behind the login",
                      files: files.slice(0, -1),
                    },
                    {
                      message: "Fix a typo in the checkout summary",
                      files: files.slice(-1),
                    },
                  ]
                : [
                    {
                      message: "Serialize session refreshes behind the login",
                      files,
                    },
                  ],
            ),
          900,
        ),
      );
    }
    case "draft_pull_request":
      return new Promise((resolve) =>
        setTimeout(
          () =>
            resolve({
              title: "Fix the race between login and session refresh",
              body: "## Summary\nLogging in while a session refresh was in flight could drop the new token.\n\n- Serialize refreshes behind the login\n- Add a regression test",
            }),
          1200,
        ),
      );
    case "pr_review_comments":
      return [];
    case "pr_failed_checks":
      return [
        {
          name: "build",
          url: "https://github.com/acme/web/actions/runs/1/job/2",
          description: "",
          log: "> Task :web:test\n\nCartSummary > renders the total in the user's currency FAILED\n    AssertionError: expected '$12.00' to equal 'CHF 12.00'\n\n1 failed, 214 passed\nProcess completed with exit code 1.",
        },
      ];
    case "open_pull_requests":
      return args.projectId === "acme-web"
        ? [
            {
              number: 47,
              title: "Add dark mode to the settings page",
              url: "https://github.com/acme/web/pull/47",
              author: "ana",
              branch: "settings-dark-mode",
              base: "main",
              approved: true,
              authored: false,
            },
            {
              number: 46,
              title: "Cache product images",
              url: "https://github.com/acme/web/pull/46",
              author: "you",
              branch: "image-cache",
              base: "main",
              approved: false,
              authored: true,
            },
            {
              number: 44,
              title: "Upgrade to React 19",
              url: "https://github.com/acme/web/pull/44",
              author: "ana",
              branch: "chore/react-19",
              base: "main",
              approved: true,
              authored: false,
            },
            {
              number: 42,
              title: "Redesign the checkout summary",
              url: "https://github.com/acme/web/pull/42",
              author: "you",
              branch: "feat/checkout-redesign",
              base: "main",
              approved: true,
              authored: true,
            },
          ]
        : [];
    case "file_diff":
      return diff;
    case "environment_templates":
      return ["worki-acme-web:20261109-1430"];
    case "isolation_doctor":
      return [
        check("binary", "Docker (sbx) is installed"),
        check("daemon", "The sandbox daemon is running"),
        check("image", "Template worki-acme-web:20261109-1430 is available"),
      ];
    case "agent_statuses":
      return [
        {
          profileId: "claude",
          name: "Claude Code",
          executable: "claude",
          envPath: "/usr/local/bin/claude",
          hostPath: "/opt/homebrew/bin/claude",
          canShare: false,
          auth: { secret: "CLAUDE_CODE_OAUTH_TOKEN", set: true },
        },
        {
          profileId: "codex",
          name: "Codex",
          executable: "codex",
          envPath: null,
          hostPath: "/opt/homebrew/bin/codex",
          canShare: false,
          auth: null,
        },
      ];
    case "secret_status":
      return (args.names as string[]).map((n) => [n, true]);
    case "ssh_hosts":
      return [];
    case "setup_scripts":
      return { project: null, repoFile: "pnpm install" };
    case "close_session": {
      const i = sessions.findIndex((s) => s.id === args.id);
      if (i >= 0) sessions.splice(i, 1);
      return null;
    }
    case "dictation_access":
      return true;
    case "chat_image":
      return chatImages[args.image];
    case "session_continue_command":
      return `sbx exec -it -w ${checkout} -e IS_SANDBOX=1 worki-feat-checkout-redesign-3f2a bash -lc 'claude --resume ${args.id}'`;
    case "check_update":
      return scene === "update" ? { version: "0.2.3" } : null;
    case "open_dialog":
      return [];
    case "fetch_remote":
      return new Promise((resolve) => setTimeout(() => resolve(null), 800));
    case "list_branches":
      return [
        "main",
        "feat/checkout-redesign",
        "fix/login-race",
        "chore/react-19",
        "feat/cart-badges",
        "fix/checkout-rounding",
        "origin/main",
        "origin/feat/checkout-redesign",
        "origin/fix/login-race",
        "origin/release/2026.11",
        "origin/feat/search-filters",
        "origin/fix/checkout-tax-rounding",
      ];
    case "run_snippet":
      return new Promise((resolve) => {
        const output = [
          { stream: "stdout", line: "> acme-web@1.0.0 test /workspace" },
          { stream: "stdout", line: "> vitest run src/checkout" },
          {
            stream: "stdout",
            line: " ✓ src/checkout/Summary.test.tsx (6 tests) 41ms",
          },
          {
            stream: "stdout",
            line: " ✓ src/checkout/Cart.test.tsx (12 tests) 88ms",
          },
          {
            stream: "stderr",
            line: "(node:42) Warning: --experimental-vm-modules is an experimental feature",
          },
          { stream: "stdout", line: " Test Files  2 passed (2)" },
          { stream: "stdout", line: "      Tests  18 passed (18)" },
        ];
        const timer = setInterval(() => {
          const line = output.shift();
          if (line) args.onOutput.onmessage?.(line);
          else finish(0);
        }, 300);
        const finish = (code: number | null) => {
          clearInterval(timer);
          snippetStops.delete(args.runId);
          resolve(code);
        };
        snippetStops.set(args.runId, () => finish(null));
      });
    case "stop_snippet":
      snippetStops.get(args.runId)?.();
      return null;
    case "restore_agent_sessions":
      return { started: 0, failed: [] };
    case "restore_remote_sessions":
      return 0;
    default:
      return null;
  }
}
