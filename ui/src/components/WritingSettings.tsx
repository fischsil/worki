import { ChevronRight } from "lucide-react";

import { DEFAULT_WRITER_COMMAND } from "../lib/api";
import { ASK_PROMPTS, type AskPrompt } from "../lib/askPrompts";
import { useUi } from "../lib/store";
import { useDefaultDefinitionCommand } from "../lib/writer";
import { Field, Input, SettingsSection, Textarea } from "./ui";

export function WritingSettings() {
  const writerCommand = useUi((s) => s.writerCommand);
  const setWriterCommand = useUi((s) => s.setWriterCommand);
  const definitionCommand = useUi((s) => s.definitionWriterCommand);
  const setDefinitionCommand = useUi((s) => s.setDefinitionWriterCommand);
  const definitionFallback = useDefaultDefinitionCommand();
  const customized = useUi((s) => Object.values(s.askPrompts).filter((p) => p != null).length);

  return (
    <SettingsSection title="Writing with an agent">
      <div className="flex flex-col gap-4">
        <CommandField
          label="Command for writing"
          hint="Writes commit messages and pull request descriptions in the background. For pull request descriptions, {fork} copies the conversation of the worktree's Claude agent when there is one; commit messages are written from the changes alone. {prompt} is the task. For Codex: codex exec {prompt}"
          command={writerCommand}
          fallback={DEFAULT_WRITER_COMMAND}
          onChange={setWriterCommand}
        />
        <CommandField
          label="Command for experts and workflows"
          hint="Writes and changes experts and workflows. A stronger model writes better ones: change the name after --model, such as to opus. Without its own command, it uses the command above if you changed that one."
          command={definitionCommand}
          fallback={definitionFallback}
          onChange={setDefinitionCommand}
        />
        <details className="group">
          <summary className="flex cursor-default items-center gap-1 text-xs font-medium text-muted select-none hover:text-fg">
            <ChevronRight size={12} className="transition-transform group-open:rotate-90" />
            Prompts{customized > 0 && <span className="font-normal text-faint"> · {customized} changed</span>}
          </summary>
          <div className="mt-3 flex flex-col gap-4">
            {(Object.keys(ASK_PROMPTS) as AskPrompt[]).map((kind) => (
              <PromptField key={kind} kind={kind} />
            ))}
          </div>
        </details>
      </div>
    </SettingsSection>
  );
}

function ResetButton({ onClick }: { onClick: () => void }) {
  return (
    <button className="self-start text-[11px] text-muted hover:text-fg" onClick={onClick}>
      Reset to default
    </button>
  );
}

function CommandField({
  label,
  hint,
  command,
  fallback,
  onChange,
}: {
  label: string;
  hint: string;
  command: string;
  fallback: string;
  onChange: (command: string) => void;
}) {
  return (
    <Field label={label} hint={hint}>
      <Input
        value={command || fallback}
        onChange={(e) => onChange(e.target.value.trim() === fallback ? "" : e.target.value)}
        spellCheck={false}
        className="h-8 font-mono text-[12px]"
      />
      {command && <ResetButton onClick={() => onChange("")} />}
    </Field>
  );
}

function PromptField({ kind }: { kind: AskPrompt }) {
  const custom = useUi((s) => s.askPrompts[kind]);
  const setPrompt = useUi((s) => s.setAskPrompt);
  const { label, hint, text } = ASK_PROMPTS[kind];
  return (
    <Field label={`Prompt: ${label}`} hint={hint}>
      <Textarea
        rows={kind === "resolveConflicts" ? 3 : 7}
        value={custom ?? text}
        onChange={(e) => setPrompt(kind, e.target.value === text ? null : e.target.value)}
        className="text-[13px]"
      />
      {custom !== undefined && <ResetButton onClick={() => setPrompt(kind, null)} />}
    </Field>
  );
}
