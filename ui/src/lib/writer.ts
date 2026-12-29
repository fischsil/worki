import { DEFAULT_DEFINITION_WRITER_COMMAND, DEFAULT_WRITER_COMMAND, type Writer } from "./api";
import { useUi } from "./store";

/** The writing command from the settings; `fork` copies that chat's conversation. */
export function useWriter(fork: string | null = null): Writer & { command: string } {
  const command = useUi((s) => s.writerCommand);
  return { fork, command: command.trim() || DEFAULT_WRITER_COMMAND };
}

/** What writes experts and workflows when they have no command of their own. */
export const useDefaultDefinitionCommand = () => useUi((s) => s.writerCommand.trim()) || DEFAULT_DEFINITION_WRITER_COMMAND;

export function useDefinitionWriter(): Writer & { command: string } {
  const command = useUi((s) => s.definitionWriterCommand);
  const fallback = useDefaultDefinitionCommand();
  return { fork: null, command: command.trim() || fallback };
}
