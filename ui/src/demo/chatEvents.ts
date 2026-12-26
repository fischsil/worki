
import { checkout } from "./fixtures";

const bash = (id: string, description: string, command: string, output: string | null, background = false) => [
  { type: "toolCall", id, name: "Bash", parent: null, input: { command, description, ...(background && { run_in_background: true }) } },
  ...(output === null ? [] : [{ type: "toolResult", id, parent: null, isError: false, output }]),
];

const timingChart = `<div class="c"><div class="h"><b>Where the checkout tests spend their time</b><span>2.41 s in total</span></div>${[
  ["Summary", 52, "1.26 s"],
  ["Cart", 24, "0.58 s"],
  ["LineItem", 14, "0.33 s"],
  ["Shipping", 10, "0.24 s"],
]
  .map(([name, share, time]) => `<div class="r"><span>${name}</span><div class="t"><i style="--w:${share}%"></i></div><b>${time}</b></div>`)
  .join("")}</div><style>.c{padding:18px 20px;border:1px solid var(--line);border-radius:14px;background:var(--elevated);font:13px/1.4 -apple-system,system-ui,sans-serif}.h{display:flex;justify-content:space-between;align-items:baseline;gap:12px;margin-bottom:14px;color:var(--muted)}.h b{font-size:14px;font-weight:600;color:var(--fg)}.r{display:grid;grid-template-columns:72px 1fr 52px;gap:14px;align-items:center;margin:10px 0;color:var(--muted)}.t{height:8px;border-radius:4px;background:var(--hover)}.t i{display:block;height:100%;width:var(--w);border-radius:4px;background:linear-gradient(90deg,color-mix(in srgb,var(--accent) 55%,transparent),var(--accent))}.r b{font-weight:500;color:var(--fg);text-align:right;font-variant-numeric:tabular-nums}</style>`;

const devServer = { id: "b1", kind: "local_bash", description: "Start the dev server" };
const testWatcher = { id: "b2", kind: "local_bash", description: "Watch the checkout tests" };
const fixtureAgent = { id: "b3", kind: "local_agent", description: "Look for slow fixtures in the other suites" };

/** The website's first screenshot: a chat at work, with jobs running in the background. Each
 * step is stamped as if it happened `ago` seconds earlier, so the timers show real-looking times. */
export const heroSteps: [number, object[]][] = [
  [
    150,
    [
      { type: "session", model: "claude-opus-5-5", permissionMode: "acceptEdits", effort: "high" },
      {
        type: "user",
        text: "The checkout tests got slow. Find out where the time goes and fix it. Keep the dev server and a test watcher running while you work.",
        attachments: [],
      },
      { type: "text", id: "h1:0", parent: null, text: "I'll start the dev server and a test watcher in the background, then profile the suite." },
    ],
  ],
  [140, [...bash("h2", "Start the dev server", "pnpm dev", "Command running in background with ID: b1", true), { type: "backgroundTasks", tasks: [devServer] }]],
  [
    132,
    [
      ...bash("h3", "Watch the checkout tests", "pnpm vitest src/checkout", "Command running in background with ID: b2", true),
      { type: "backgroundTasks", tasks: [devServer, testWatcher] },
      ...bash("h4", "Profile the checkout tests", "pnpm vitest run src/checkout --reporter=json", "4 test files, 31 tests, 2.41 s"),
      {
        type: "text",
        id: "h5:0",
        parent: null,
        text: `Half the time goes to \`Summary\`:\n\n\`\`\`html\n${timingChart}\n\`\`\`\n\nIt renders the whole cart again for every case. I'll share one fixture and mock the price API, and have an agent check the other suites for the same pattern.`,
      },
    ],
  ],
  [
    70,
    [
      { type: "backgroundTasks", tasks: [devServer, testWatcher, fixtureAgent] },
      {
        type: "toolCall",
        id: "h6",
        name: "Edit",
        parent: null,
        input: { file_path: `${checkout}/src/checkout/Summary.test.tsx`, old_string: "render(<Summary cart={makeCart()} />)", new_string: "render(<Summary cart={cart} />)" },
      },
      { type: "toolResult", id: "h6", parent: null, isError: false, output: "The file was updated." },
    ],
  ],
  [24, bash("h7", "Run the checkout tests with timings", "pnpm vitest run src/checkout --reporter=verbose", null)],
];

export const claudeOptions = {
  permissionModes: ["default", "acceptEdits", "plan", "auto"],
  models: [
      { value: "default", model: "claude-opus-5-5", label: "Default (recommended)", description: "Opus 5.5", effortLevels: ["low", "medium", "high", "xhigh", "max"] },
      { value: "opus", model: "claude-opus-5-5", label: "Opus 5.5", description: "For complex work", effortLevels: ["low", "medium", "high", "xhigh", "max"] },
      { value: "sonnet", model: "claude-sonnet-5-5", label: "Sonnet 5.5", description: "Fast everyday coding", effortLevels: ["low", "medium", "high", "xhigh", "max"] },
      { value: "haiku", model: "claude-haiku-5-5", label: "Haiku 5.5", description: "Fastest", effortLevels: ["low", "medium", "high"] },
  ],
};

export const codexOptions = {
  permissionModes: ["untrusted", "on-request", "never"],
  models: [
    { value: "gpt-6-luna", model: "gpt-6-luna", label: "GPT-6 Luna", description: null, effortLevels: ["low", "medium", "high", "xhigh", "max"] },
    { value: "gpt-5.6-luna", model: "gpt-5.6-luna", label: "GPT-5.6 Luna", description: null, effortLevels: ["low", "medium", "high", "xhigh", "max"] },
  ],
};

export const chatEvents: object[] = [
  { type: "options", ...claudeOptions },
  {
    type: "commands",
    commands: [
      { trigger: "/compact", description: "Clear the conversation history but keep a summary in context", argumentHint: "<optional custom summarization instructions>" },
      { trigger: "/context", description: "Show current context usage", argumentHint: null },
      { trigger: "/cost", description: "Show the total cost and duration of the current session", argumentHint: null },
      { trigger: "/init", description: "Initialize a new CLAUDE.md file with codebase documentation", argumentHint: null },
      { trigger: "/review", description: "Review a pull request", argumentHint: "<pr number>" },
      { trigger: "/security-review", description: "Complete a security review of the pending changes on the current branch", argumentHint: null },
      { trigger: "/simplify", description: "Review the changed code for reuse, simplification and efficiency, then apply the fixes", argumentHint: null },
    ],
  },
  { type: "session", model: "claude-opus-5-5", permissionMode: "default", effort: "high" },
  {
    type: "user",
    text: "The empty cart shows a total of $0.00 with shipping. Hide the summary when the cart is empty and add a test.",
    attachments: [{ name: "empty-cart.png", image: 0 }],
  },
  { type: "text", id: "m1:0", parent: null, text: "I'll look at how the summary handles an empty cart first." },
  { type: "toolCall", id: "t1", name: "Read", parent: null, input: { file_path: `${checkout}/src/checkout/Summary.tsx` } },
  { type: "toolResult", id: "t1", parent: null, isError: false, output: "export function Summary({ cart }: Props) {\n  const subtotal = …" },
  { type: "backgroundTasks", tasks: [{ id: "b1", kind: "local_bash", description: "Start the dev server" }] },
  {
    type: "toolCall",
    id: "t2",
    name: "Edit",
    parent: null,
    input: {
      file_path: `${checkout}/src/checkout/Summary.tsx`,
      old_string: "export function Summary({ cart }: Props) {",
      new_string: "export function Summary({ cart }: Props) {\n  if (cart.items.length === 0) return null;",
    },
  },
  { type: "toolResult", id: "t2", parent: null, isError: false, output: "The file was updated." },
  {
    type: "toolCall",
    id: "t3",
    name: "mcp__worki__run_agent",
    parent: null,
    input: { agent: "agy", task: "Review the change to `Summary.tsx` for carts with only free items." },
  },
  {
    type: "toolResult",
    id: "t3",
    parent: null,
    isError: false,
    output: "Looks right. A cart with only free items still has items, so the summary shows **$0.00**, which is correct.",
  },
  {
    type: "text",
    id: "m2:0",
    parent: null,
    text: "The summary now renders nothing for an **empty cart**. I added a test:\n\n- `hides the summary for an empty cart`\n\nNext I'll run the checkout tests.",
  },
  {
    type: "text",
    id: "m2b:0",
    parent: null,
    text: "How the summary decides what to show:\n\n```mermaid\nflowchart LR\n  A[Cart] --> B{Items?}\n  B -- none --> C[Hide summary]\n  B -- some --> D[Subtotal + shipping]\n  D --> E[Total]\n```\n\nAnd the card layout:\n\n```svg\n<svg xmlns=\"http://www.w3.org/2000/svg\" width=\"240\" height=\"90\" viewBox=\"0 0 240 90\"><rect x=\"4\" y=\"4\" width=\"232\" height=\"82\" rx=\"8\" fill=\"#f6f8fa\" stroke=\"#d0d7de\"/><text x=\"16\" y=\"30\" font-size=\"13\" fill=\"#57606a\">Subtotal</text><text x=\"16\" y=\"52\" font-size=\"13\" fill=\"#57606a\">Shipping</text><text x=\"16\" y=\"74\" font-size=\"14\" font-weight=\"bold\" fill=\"#24292f\">Total</text><script>alert(1)</script></svg>\n```",
  },
  {
    type: "text",
    id: "m2c:0",
    parent: null,
    text: "Test timing per file:\n\n```html\n<div class=\"chart\"><h4>Checkout test time (ms)</h4><div class=\"row\"><span>Summary</span><i style=\"--w:82%\"></i><b>431</b></div><div class=\"row\"><span>LineItem</span><i style=\"--w:36%\"></i><b>188</b></div><div class=\"row\"><span>Cart</span><i style=\"--w:58%\"></i><b>302</b></div></div><style>.chart{padding:14px 16px;border:1px solid var(--line);border-radius:10px;background:var(--elevated)}h4{margin:0 0 10px;font-weight:600;color:var(--fg)}.row{display:grid;grid-template-columns:72px 1fr 40px;align-items:center;gap:10px;margin:6px 0;color:var(--muted)}i{display:block;height:10px;width:var(--w);border-radius:5px;background:var(--accent)}b{font-weight:500;color:var(--fg);text-align:right}</style>\n```",
  },
  {
    type: "permission",
    requestId: "p1",
    tool: "Bash",
    input: { command: "pnpm vitest run src/checkout", description: "Run the checkout tests" },
    questions: [],
  },
];
/** The multi-agent screenshot: Claude makes a change while Codex reviews it and Antigravity writes
 * its end-to-end tests, each in its own sandbox. Stamped like the hero's steps. */
const delegate = (id: string, agent: string, task: string, answer: string | null) => [
  { type: "toolCall", id, name: "mcp__worki__run_agent", parent: null, input: { agent, task } },
  answer === null
    ? { type: "toolProgress", id, text: "Bash pnpm test checkout" }
    : { type: "toolResult", id, parent: null, isError: false, output: answer },
];

export const agentsSteps: [number, object[]][] = [
  [
    420,
    [
      { type: "session", model: "claude-opus-5-5", permissionMode: "acceptEdits", effort: "high" },
      {
        type: "user",
        text: "Hide the checkout summary for an empty cart. Have Codex review it and Antigravity write the end-to-end tests while you work.",
        attachments: [],
      },
      {
        type: "text",
        id: "a1:0",
        parent: null,
        text: "I'll make the change, then hand the review to **Codex** and the end-to-end tests to **Antigravity**. They work in their own sandboxes at the same time.",
      },
      {
        type: "toolCall",
        id: "a2",
        name: "Edit",
        parent: null,
        input: {
          file_path: `${checkout}/src/checkout/Summary.tsx`,
          old_string: "export function Summary({ cart }: Props) {",
          new_string: "export function Summary({ cart }: Props) {\n  if (cart.items.length === 0) return null;",
        },
      },
      { type: "toolResult", id: "a2", parent: null, isError: false, output: "The file was updated." },
    ],
  ],
  [
    300,
    [
      ...delegate(
        "a3",
        "codex",
        "Review the empty-cart change to the checkout summary.",
        "**One issue.** `cart.items` is `undefined` while the cart loads, so the check throws. Guard it with `cart.items?.length`.",
      ),
      ...delegate(
        "a4",
        "agy",
        "Write Playwright tests for the checkout summary with an empty and a full cart.",
        "Added `e2e/checkout-summary.spec.ts`:\n\n- ✓ hides the summary for an empty cart\n- ✓ shows subtotal, shipping and total for a full cart\n\nBoth pass in Chromium and WebKit.",
      ),
      {
        type: "text",
        id: "a5:0",
        parent: null,
        text: "Codex caught a real one: **the cart is `undefined` while it loads**. I'll guard it and ask Codex to check the fix against Antigravity's tests.",
      },
      {
        type: "toolCall",
        id: "a6",
        name: "Edit",
        parent: null,
        input: {
          file_path: `${checkout}/src/checkout/Summary.tsx`,
          old_string: "if (cart.items.length === 0) return null;",
          new_string: "if (!cart.items?.length) return null;",
        },
      },
      { type: "toolResult", id: "a6", parent: null, isError: false, output: "The file was updated." },
    ],
  ],
  [48, delegate("a7", "codex", "Check the fix and run the unit and end-to-end tests once more.", null)],
];

const esc = "\x1b[";
const c = (code: string, text: string) => `${esc}${code}m${text}${esc}0m`;
export const terminal = [
  `${c("38;5;209", "✻")} ${c("1", "Welcome to Claude Code")}`,
  `  ${c("90", checkout)}`,
  "",
  `${c("1", ">")} Redesign the checkout summary as a card with subtotal, shipping and`,
  `  total rows, show a skeleton while loading, and keep the tests green.`,
  "",
  `${c("38;5;209", "●")} I'll start with the current summary and its tests.`,
  "",
  `${c("32", "●")} ${c("1", "Read")}(src/checkout/Summary.tsx)`,
  `  ${c("90", "└ Read 24 lines")}`,
  `${c("32", "●")} ${c("1", "Update")}(src/checkout/Summary.tsx)`,
  `  ${c("90", "└ Updated src/checkout/Summary.tsx with 21 additions and 7 removals")}`,
  `     ${c("90", " 8")} ${c("31", "-  const total = cart.items.reduce((sum, i) => sum + i.price * i.qty, 0);")}`,
  `     ${c("90", " 8")} ${c("32", "+  const subtotal = cart.items.reduce((sum, i) => sum + i.price * i.qty, 0);")}`,
  `     ${c("90", " 9")} ${c("32", "+  const total = subtotal + cart.shipping - cart.discount;")}`,
  `     ${c("90", "11")} ${c("32", "+  if (loading) return <LineItemSkeleton rows={3} />;")}`,
  "",
  `${c("32", "●")} ${c("1", "Bash")}(pnpm vitest run src/checkout)`,
  `  ${c("90", "└")} ${c("32", "✓")} src/checkout/Summary.test.tsx ${c("90", "(9 tests) 412ms")}`,
  `    ${c("32", "✓")} src/checkout/LineItem.test.tsx ${c("90", "(5 tests) 188ms")}`,
  `    ${c("1", "Test Files")}  ${c("32", "2 passed")} ${c("90", "(2)")}`,
  "",
  `${c("38;5;209", "✻ Polishing the empty-cart state…")} ${c("90", "(38s · ↓ 2.1k tokens · esc to interrupt)")}`,
  "",
].join("\r\n");
