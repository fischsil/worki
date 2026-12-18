// crates/worki-app/src/risk.rs holds the same rules for notifications: change both together.
const RISKY_COMMAND = new RegExp(
  [
    String.raw`\bgit\s+push\b.*(\s--force\b|\s--force-with-lease\b|\s-f\b|\s\+\S)`,
    String.raw`\bgit\s+push\b.*\s--delete\b`,
    String.raw`\bgit\s+reset\s+--hard\b`,
    String.raw`\bgit\s+(clean|checkout)\s+.*-f\b`,
    String.raw`\bgit\s+branch\s+-D\b`,
    String.raw`\brm\s+(-\w*[rf]|--recursive|--force)`,
    String.raw`\bsudo\b`,
    String.raw`\b(kubectl|helm|terraform|pulumi)\s+(apply|delete|destroy|up|uninstall)\b`,
    String.raw`\b(deploy|publish|release)\b`,
    String.raw`\bgh\s+(pr\s+merge|release\s+create|repo\s+delete)\b`,
    String.raw`\bdrop\s+(table|database)\b`,
    String.raw`\b(curl|wget)\b.*\|\s*(ba|z)?sh\b`,
  ].join("|"),
  "i",
);

const command = (input: Record<string, unknown>) => (typeof input.command === "string" ? input.command : "");

/** What a tool call can break beyond the worktree, or null when nothing on the list matches. */
export function riskOf(tool: string, input: Record<string, unknown>): string | null {
  if (tool !== "Bash") return null;
  return RISKY_COMMAND.test(command(input)) ? "This command can change things outside the worktree or delete data." : null;
}

const READ_ONLY = new Set(["Read", "Grep", "Glob", "LS", "NotebookRead", "TodoWrite"]);

/** Whether a permission is safe to allow from a list or a notification, without the conversation:
 *  only tools known to stay inside the worktree. */
export function quickAllowable(tool: string, input: Record<string, unknown>, root: string): boolean {
  if (READ_ONLY.has(tool)) return true;
  if (tool === "Bash") return !!command(input) && !riskOf(tool, input);
  if (tool === "Edit" || tool === "Write" || tool === "MultiEdit") {
    const path = typeof input.file_path === "string" ? input.file_path : "";
    return path.startsWith(`${root}/`) && !path.includes("/../");
  }
  return false;
}
