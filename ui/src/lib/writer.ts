import { DEFAULT_WRITER_COMMAND, type Writer } from "./api";
import { useUi } from "./store";

/** The writing command from the settings; `fork` copies that chat's conversation. */
export function useWriter(fork: string | null = null): Writer & { command: string } {
  const command = useUi((s) => s.writerCommand);
  return { fork, command: command.trim() || DEFAULT_WRITER_COMMAND };
}
