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
    hint: "{request} is what the user asked for, {current} the expert's SKILL.md (empty for a new one), {agents} the agents and {models} their models to pick from. worki adds how to answer at the end.",
    text: "Write an expert for worki: a SKILL.md file that a coding agent follows as one step of a workflow. Change the current file as asked, or write a new one when it is empty.\n\nThe frontmatter has these keys, all required: name, description (one line: what the expert does), agent (an agent id from the list below), model and effort (both from the models below, exactly as written; never \"default\"). An expert that only reviews or plans must say in its instructions that it changes no files. Below the frontmatter, write the instructions in Markdown: what to do, how to check the work and what the final message must report.\n\nAgents:\n{agents}\n\nModels of each agent:\n{models}\n\nThe user asks:\n{request}\n\nCurrent file:\n{current}",
  },
  workflow: {
    label: "Workflows",
    hint: "{request} is what the user asked for, {current} the workflow's YAML, {experts} the experts, {agents} the agents and {models} their models to pick from. worki adds how to answer at the end.",
    text: "Write a worki workflow: a YAML file whose steps run one after another in one worktree. Change the current workflow as asked.\n\nKeys: name, and steps, a list. A step is one of:\n- expert: <expert id>, with an optional input: <text>\n- prompt: <text>, with agent: <agent id>, model and effort\n- wait_for: me, which waits for the user's OK\n- parallel: a list of two or more expert or prompt steps that run at the same time, such as a review and writing tests. They share the worktree, so they must not change the same files.\nAn expert, prompt or parallel step may have on_failure (on a parallel step, not on its steps): stop (the default), continue, or {back_to_step: <earlier step number, from 1>, max: <times>}. back_to_step must be lower than the step's own number.\n\nHow a run works:\n- Every step is a new chat that remembers nothing. It gets its own prompt, the text the user typed when starting the run, and the latest final message of every step that ran before it, each marked with its step number. It also sees the files that earlier steps changed in the worktree.\n- So hand results over in the final message, not in files such as plan.md. Only the last message counts, not what the agent wrote before it. When later steps need a result, such as a ticket or a plan, the prompt must say to put all of it in the final message, not a summary. In the prompts, name the step a result comes from, such as \"the plan of step 2\".\n- wait_for: me is only an OK button. The user can't type or choose anything there. Add it only where the user asks to approve or check something before the run goes on. Otherwise leave it out, also between a plan and its implementation: a passed review is enough to go on. A step that asks the user a question needs no wait_for: me.\n- When a step needs an answer from the user, its prompt must tell the agent to ask with its question tool (AskUserQuestion), not in plain text, and to go on with the work in the same step. A question in plain text ends the step. Use a Claude agent for such a step. Never split listing choices, asking and using the answer over several steps.\n- A step fails only when its final message ends with \"Result: failure\". An agent that finished a review reports success, even if it found problems. So the prompt (or an expert's input) of a review with back_to_step must say: end with \"Result: failure\" if changes are required, even though the review is done, else with \"Result: success\".\n- back_to_step runs that step again in a new chat, which gets its own earlier final message and the review. The prompt of that step must cover both cases: the first run, and fixing what the review asks for without starting over or asking the user again. Its new final message replaces the earlier one for all later steps, so it must again be complete, not a list of changes.\n- Every review step, also the last one of the workflow, needs on_failure with back_to_step to the step that did the work, unless a later step fixes its findings. Else nobody acts on the review.\n- Take each model and effort from the models below, exactly as written. Never write \"default\". When a model lists no effort, write medium.\n\nBefore you answer, go through the run step by step, also when a review fails, and check that each step has everything it needs.\n\nExperts:\n{experts}\n\nAgents:\n{agents}\n\nModels of each agent:\n{models}\n\nThe user asks:\n{request}\n\nCurrent workflow:\n{current}",
  },
};

/** The user's prompt for an "Ask agent" task, or the default, with `{name}` placeholders filled in. */
export function askPrompt(kind: AskPrompt, vars: Record<string, string> = {}): string {
  const text = useUi.getState().askPrompts[kind]?.trim() || ASK_PROMPTS[kind].text;
  return text.replace(/\{(\w+)\}/g, (all, name: string) => vars[name] ?? all);
}
