
import { type ProjectEnvironment, type RemoteControl } from "../lib/api";

const requested = new URLSearchParams(location.search).get("scene") ?? "main";
export const phone = requested.startsWith("phone-");
export const scene = phone ? requested.slice("phone-".length) : requested;

const EMPTY_CART = `data:image/svg+xml,${encodeURIComponent(`<svg xmlns="http://www.w3.org/2000/svg" width="480" height="270" font-family="-apple-system, sans-serif">
  <rect width="480" height="270" fill="#f6f6f7"/>
  <rect x="120" y="40" width="240" height="190" rx="12" fill="#fff" stroke="#e2e2e6"/>
  <text x="144" y="78" font-size="16" font-weight="600" fill="#1d1d20">Order summary</text>
  <text x="144" y="118" font-size="13" fill="#6b6b73">Subtotal</text><text x="336" y="118" font-size="13" fill="#1d1d20" text-anchor="end">$0.00</text>
  <text x="144" y="146" font-size="13" fill="#6b6b73">Shipping</text><text x="336" y="146" font-size="13" fill="#1d1d20" text-anchor="end">$0.00</text>
  <line x1="144" y1="164" x2="336" y2="164" stroke="#e2e2e6"/>
  <text x="144" y="194" font-size="14" font-weight="600" fill="#1d1d20">Total</text><text x="336" y="194" font-size="14" font-weight="600" fill="#d93025" text-anchor="end">$0.00</text>
</svg>`)}`;
export const chatImages = [EMPTY_CART];

const ROOT = "/Users/dev/worki/worktrees";
export const now = Math.floor(Date.now() / 1000);
export const remoteOff: RemoteControl = { state: "off", url: null, pairing: false, pairingCode: null, pairingExpires: null };

export const DEFAULT_CLAUDE_SETTINGS = {
  sandbox: {
    enabled: false,
    allowUnsandboxedCommands: true,
    network: { allowAllUnixSockets: true },
    filesystem: { allowWrite: ["/"] },
  },
};

export const accountTokens = new Set<string>();
export const projectEnvironments: Record<string, ProjectEnvironment> = {};

export const projects = [
  project("acme-web", "/Users/dev/src/acme-web"),
  project("payments-api", "/Users/dev/src/payments-api"),
];

export function project(name: string, repoPath: string, kind: "git" | "folder" = "git") {
  return {
    id: name,
    name,
    repoPath,
    kind,
    worktreeRoot: kind === "git" ? `${ROOT}/${name}` : repoPath,
    defaultBase: kind === "git" ? "main" : "",
    isolation: { kind: "inherit" },
    setupScript: null,
    remote: null,
  };
}

const wt = (p: string, branch: string | null, isMain = false) => ({
  path: isMain ? projects.find((x) => x.id === p)!.repoPath : `${ROOT}/${p}/${branch!.replace(/\//g, "-")}`,
  branch: (branch ?? "main") as string | null,
  base: null as string | null,
  head: "abc1234",
  isMain,
  locked: false,
  prunable: false,
});

export const worktrees: Record<string, ReturnType<typeof wt>[]> = {
  "acme-web": [wt("acme-web", null, true), wt("acme-web", "feat/checkout-redesign"), wt("acme-web", "fix/login-race")],
  "payments-api": [wt("payments-api", null, true), wt("payments-api", "feat/refund-webhooks")],
};

export const checkout = worktrees["acme-web"][1].path;
export const login = worktrees["acme-web"][2].path;
const refunds = worktrees["payments-api"][1].path;

export const file = (path: string, code: string, added = 0, removed = 0) => ({
  path,
  code,
  lines: { added, removed },
});
export const status: Record<string, unknown> = {
  [checkout]: {
    changedFiles: [
      file("src/checkout/Summary.tsx", " M", 12, 5),
      file("src/checkout/summary.css", "??", 38),
      file("src/checkout/Summary.test.tsx", " M", 24, 2),
    ],
    insertions: 61,
    deletions: 9,
    ahead: 2,
    behind: 0,
    upstream: "origin/feat/checkout-redesign",
    conflicts: [],
    stopped: null,
  },
  [login]: { changedFiles: [file("src/auth/session.ts", " M")], insertions: 12, deletions: 4, ahead: 0, behind: 0, upstream: null, conflicts: [], stopped: null },
};
export const clean = { changedFiles: [], insertions: 0, deletions: 0, ahead: 0, behind: 0, upstream: "origin/main", conflicts: [], stopped: null };

export const commits = [
  { sha: "a1b2c3d4", subject: "Show a skeleton while the cart loads", author: "Claude", time: now - 25 * 60 },
  { sha: "b2c3d4e5", subject: "Render the checkout summary as a card", author: "Claude", time: now - 70 * 60 },
  { sha: "c3d4e5f6", subject: "Split shipping and discount into their own rows", author: "Claude", time: now - 3 * 3600 },
];

export const shellPrompt = "\x1b[32mdev@mac\x1b[0m \x1b[34m~/worki/worktrees/acme-web/checkout-redesign\x1b[0m $ pnpm test\r\n\r\n \x1b[32m✓\x1b[0m 128 tests passed (2.4s)\r\n\r\n\x1b[32mdev@mac\x1b[0m \x1b[34m~/worki/worktrees/acme-web/checkout-redesign\x1b[0m $ ";

export const isolation = { kind: "dockerSandbox", template: "worki-acme-web:20261109-1430" };

export const session = (id: string, path: string, activity: string, extra: Record<string, unknown> = {}) => ({
  size: extra.kind === "chat" ? null : { cols: 120, rows: 32 },
  id,
  kind: "terminal",
  worktreePath: path,
  profileId: "claude",
  title: "Claude Code",
  runAs: "sbx: worki-" + path.split("/").pop(),
  resumable: false,
  panel: false,
  state: { kind: "running" },
  activity,
  attention: null,
  request: null,
  createdAt: now,
  stateSince: now,
  usage: [{ model: "claude-opus-5-5", input: 2400, output: 38_000, cacheWrite: 120_000, cacheWrite1h: 0, cacheRead: 1_400_000 }],
  agent: {
    model: "Opus 5.5",
    effort: "high",
    fastMode: false,
    thinking: true,
    permissionMode: "acceptEdits",
    contextUsed: 34,
    contextSize: 200_000,
    costUsd: 1.84,
    outputStyle: "default",
    version: "2.1.319",
  },
  ...extra,
});

export const sessions = [
  ...(phone || ["agents", "start", "hero", "chat"].includes(scene) ? [] : [session("s1", checkout, "working", { account: { email: "me@example.com", plan: "pro", organization: null, token: false, tokenName: null } })]),
  session("s2", login, "waiting", {
    attention: "Claude needs your permission to use Bash",
    ...(scene === "agents" && { profileId: "codex", title: "Codex", attention: "Codex wants to run pnpm install" }),
  }),
  session("s3", refunds, "working", { stateSince: now + 5 }),
  ...(scene === "start" ? [] : [session("s5", checkout, scene === "chat" ? "waiting" : "working", {
    kind: "chat",
    attention: scene === "chat" ? "Allow Bash?" : null,
    createdAt: now + 1,
    agent: {
      model: "Opus 5.5",
      effort: "high",
      permissionMode: "default",
      contextUsed: 34,
      contextSize: 200_000,
      costUsd: 1.84,
      version: "2.1.319",
      account: { email: "dev@acme.com", plan: "Claude Max", organization: "Acme", token: false, tokenName: null },
      remoteControl:
        scene === "hero" || scene === "chat"
          ? { ...remoteOff, state: "connected", url: "https://claude.ai/code/session_demo" }
          : remoteOff,
    },
  })]),
  ...(scene === "agents"
    ? [
        session("s6", checkout, "working", { kind: "chat", profileId: "codex", title: "Codex", createdAt: now + 2, agent: null, usage: [] }),
        session("s7", checkout, "working", { profileId: "agy", title: "Antigravity", createdAt: now + 3, agent: null, usage: [] }),
      ]
    : []),
];

export const snippetStops = new Map<string, () => void>();

export const diff = `diff --git a/src/checkout/Summary.tsx b/src/checkout/Summary.tsx
--- a/src/checkout/Summary.tsx
+++ b/src/checkout/Summary.tsx
@@ -1,20 +1,26 @@
 import { useCart } from "../cart";
 import { Money } from "../ui/Money";
+import { LineItemSkeleton } from "./LineItem";
+import "./summary.css";
 
 export function Summary() {
-  const { cart } = useCart();
-  const total = cart.items.reduce((sum, i) => sum + i.price * i.qty, 0);
+  const { cart, loading } = useCart();
+  const subtotal = cart.items.reduce((sum, i) => sum + i.price * i.qty, 0);
+  const total = subtotal + cart.shipping - cart.discount;
+
+  if (loading) return <LineItemSkeleton rows={3} />;
 
   return (
-    <div className="summary">
-      <Money value={total} />
-    </div>
+    <section className="summary-card">
+      <Row label="Subtotal" value={subtotal} />
+      <Row label="Shipping" value={cart.shipping} />
+      <Row label="Total" value={total} strong />
+    </section>
   );
 }
`;

export const apps = [
  { id: "vscode", name: "Visual Studio Code", path: "/Applications/Visual Studio Code.app" },
  { id: "idea", name: "IntelliJ IDEA", path: "/Applications/IntelliJ IDEA.app" },
];

export const check = (id: string, label: string) => ({ id, label, ok: true, detail: null, fix: null });

const info = (line: string) => ({ stream: "info", line });
const at = (agoMs: number) => Date.now() - agoMs;
export const activities = [
  {
    id: 3,
    title: "Start Claude Code",
    projectId: "payments-api",
    worktreePath: refunds,
    status: scene === "activity" ? "running" : "done",
    startedAt: at(9_000),
    finishedAt: scene === "activity" ? null : at(1_000),
    error: null,
    lines: [
      info("Checking Docker (sbx) is ready…"),
      { stream: "command", line: "sbx version" },
      info("Getting the worktree's container ready…"),
      { stream: "command", line: "sbx ls --json" },
      { stream: "command", line: "sbx run -d worki-payments-api-feat-refund-webhooks" },
      info("Checking Claude Code is installed…"),
      { stream: "command", line: "sbx exec worki-payments-api-feat-refund-webhooks bash -lc 'command -v claude'" },
      info("Claude Code isn't installed here yet. Installing it…"),
      { stream: "command", line: "sbx exec worki-payments-api-feat-refund-webhooks bash -lc 'curl -fsSL https://claude.ai/install.sh | bash'" },
    ],
  },
  {
    id: 2,
    title: "Create worktree fix/login-race",
    projectId: "acme-web",
    worktreePath: login,
    status: "done",
    startedAt: at(120_000),
    finishedAt: at(112_000),
    error: null,
    lines: [
      { stream: "command", line: "git -C /Users/dev/src/acme-web show-ref --verify --quiet refs/heads/fix/login-race" },
      { stream: "command", line: "git -C /Users/dev/src/acme-web rev-parse --verify --quiet 'main^{commit}'" },
      info("Creating worktree fix/login-race from main…"),
      { stream: "command", line: "git -C /Users/dev/src/acme-web worktree add --no-track -b fix/login-race /Users/dev/worki/worktrees/acme-web/fix-login-race main" },
      info("Running setup script as you…"),
      { stream: "stdout", line: "added 812 packages in 6s" },
      info("Done."),
    ],
  },
  {
    id: 1,
    title: "Save snapshot node-22",
    projectId: "payments-api",
    worktreePath: refunds,
    status: "failed",
    startedAt: at(600_000),
    finishedAt: at(559_000),
    error: "docker commit: no space left on device",
    lines: [info("Saving the worktree's environment as an image…")],
  },
];

export const HOUR = 3600;
export const jobSpec = (name: string, prompt: string, profileId: string, schedule: unknown, place: unknown, model: string | null = null, effort: string | null = null, reuseSession = false) => ({
  name, prompt, profileId, model, effort, permissionMode: null, schedule, place, isolation: { kind: "inherit" }, catchUp: true, reuseSession,
});
export const jobRun = (id: string, jobId: string, ago: number, status: string, message: string | null, worktreePath: string | null = null, seen = false) => ({
  id, jobId, startedAt: now - ago, finishedAt: status === "running" || status === "waiting" ? null : now - ago + 600,
  status, message, sessionId: worktreePath ? `run-${id}` : null, worktreePath, seen,
});
export const weekdays = { kind: "days", days: [0, 1, 2, 3, 4], at: "08:30" };
