import { useUi } from "./store";

export type AskPrompt = "commitMessage" | "resolveConflicts" | "finishConflicts" | "pullRequest" | "expert" | "workflow";

export const ASK_PROMPTS: Record<AskPrompt, { label: string; hint: string; text: string }> = {
  commitMessage: {
    label: "Commits",
    hint: "{files} lists the checked files, {diff} is their diff and {log} the latest commit messages. worki adds how to answer at the end.",
    text: "Split the changes below into commits and write their messages, in the style of these recent commit messages:\n{log}\n\nUse one commit unless the changes are clearly separate (unrelated fixes, a refactoring next to a feature); then make one commit per change. Subject: imperative mood, under 72 characters. Add a short body only when the reason for the change isn't obvious from the subject.\n\nFiles:\n{files}\n\nChanges:\n{diff}",
  },
  resolveConflicts: {
    label: "Rebase with the agent",
    hint: "Sent to the worktree's agent when a plain rebase fails. {base} is the base branch, {problem} what went wrong, {files} the conflicting files, if any.",
    text: "Rebase this branch onto {base}. A plain `git rebase` didn't work ({problem}) and was undone. Do the whole rebase: keep the uncommitted changes, resolve every conflict keeping both sides' intent and continue until the rebase is done. Run the tests afterwards.",
  },
  finishConflicts: {
    label: "Resolve merge conflicts",
    hint: "Sent to the worktree's agent when the worktree has conflicts. {operation} is what stopped on them (merge, rebase, cherry-pick, revert or git operation), {files} the conflicting files.",
    text: "The {operation} in this worktree stopped on conflicts in {files}. Resolve them keeping both sides' intent, finish the {operation} and run the tests.",
  },
  pullRequest: {
    label: "Pull request title and description",
    hint: "{base} is the base branch, {commits} the branch's commits, {files} the changed files and {diff} the diff. worki adds how to answer at the end.",
    text: "Write a GitHub pull request title and description for the changes this branch makes compared with {base}. Title: imperative mood, under 72 characters. Description: Markdown with a short summary of what changes and why, then a bullet list of the notable changes, and anything reviewers should test.\n\nCommits:\n{commits}\n\nChanged files:\n{files}\n\nDiff:\n{diff}",
  },
  expert: {
    label: "Experts",
    hint: "{request} is what the user asked for, {current} the expert's SKILL.md (empty for a new one) and {agents} the agents to pick from. worki adds how to answer at the end.",
    text: "Write an expert for worki: a SKILL.md file that a coding agent follows as one step of a workflow. Change the current file as asked, or write a new one when it is empty.\n\nThe frontmatter has these keys, all required: name, description (one line: what the expert does), agent (an agent id from the list below), model, effort (low, medium or high) and permission (\"edit files\" or \"read only\"; use read only for experts that only review or plan). Below the frontmatter, write the instructions in Markdown: what to do, how to check the work and what the final message must report.\n\nAgents:\n{agents}\n\nThe user asks:\n{request}\n\nCurrent file:\n{current}",
  },
  workflow: {
    label: "Workflows",
    hint: "{request} is what the user asked for, {current} the workflow's YAML, {experts} the experts and {agents} the agents to pick from. worki adds how to answer at the end.",
    text: "Write a worki workflow: a YAML file whose steps run one after another in one worktree. Change the current workflow as asked.\n\nKeys: name, and steps, a list. A step is one of:\n- expert: <expert id>, with an optional input: <text>\n- prompt: <text>, with agent: <agent id>, model and effort (low, medium or high)\n- wait_for: me, which waits for the user's OK\n- parallel: a list of two or more expert or prompt steps that run at the same time, such as a review and writing tests. At most one of them may edit files: a prompt step or an expert that edits files.\nAn expert, prompt or parallel step may have on_failure (on a parallel step, not on its steps): stop (the default), continue, or {back_to_step: <earlier step number, from 1>, max: <times>}.\n\nExperts:\n{experts}\n\nAgents:\n{agents}\n\nThe user asks:\n{request}\n\nCurrent workflow:\n{current}",
  },
};

/** The user's prompt for an "Ask agent" task, or the default, with `{name}` placeholders filled in. */
export function askPrompt(kind: AskPrompt, vars: Record<string, string> = {}): string {
  const text = useUi.getState().askPrompts[kind]?.trim() || ASK_PROMPTS[kind].text;
  return text.replace(/\{(\w+)\}/g, (all, name: string) => vars[name] ?? all);
}
