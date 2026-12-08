import { useQuery } from "@tanstack/react-query";
import { openUrl } from "@tauri-apps/plugin-opener";
import clsx from "clsx";
import { Check, Copy, ExternalLink, KeyRound, LoaderCircle, PowerOff, Smartphone } from "lucide-react";

import {
  api,
  type ChatSetting,
  errorMessage,
  executableOf,
  type RemoteControl as Remote,
  type SessionInfo,
} from "../lib/api";
import { useAgentSettings } from "../lib/queries";
import { useNow } from "../lib/time";
import { toast } from "../lib/toast";
import { useCopy } from "../lib/useCopy";
import { Menu } from "./ui";

const barButton =
  "relative flex h-6 w-7 shrink-0 items-center justify-center border-l border-line text-muted hover:bg-hover hover:text-fg";

/** Remote Control for the session: switched over the chat protocol for a chat, or with Claude
 * Code's own /remote-control in a terminal. */
export function RemoteControl({ session }: { session: SessionInfo }) {
  if (session.kind === "chat")
    return session.agent.remoteControl ? <ChatRemote session={session} remote={session.agent.remoteControl} /> : null;
  return <TerminalRemote session={session} />;
}

function TerminalRemote({ session }: { session: SessionInfo }) {
  const { data: settings } = useAgentSettings();
  const command = settings?.profiles.find((p) => p.id === session.profileId)?.command;
  if (!command || executableOf(command) !== "claude") return null;
  return (
    <button
      onClick={() => api.writeSession(session.id, "/remote-control\r").catch((e) => toast(errorMessage(e)))}
      aria-label="Remote Control"
      title="Run /remote-control in Claude Code, to continue this session from claude.ai/code or the Claude app"
      className={barButton}
    >
      <Smartphone size={11} />
    </button>
  );
}

function pairingTitle(failed: boolean, code: string | null) {
  if (failed) return "Remote Control couldn't connect.";
  if (code) return `Enter ${code} in the ChatGPT app to pair it.`;
  return "Remote Control is on. Devices you paired can continue this chat from the ChatGPT app.";
}

/** The pairing code while it can still be used. */
function usePairingCode(remote: Remote) {
  const expires = remote.pairingExpires === null ? null : remote.pairingExpires * 1000;
  const now = useNow(expires !== null && expires > Date.now());
  return expires !== null && expires <= now ? null : remote.pairingCode;
}

function ChatRemote({ session, remote }: { session: SessionInfo; remote: Remote }) {
  const { copied, copy } = useCopy();
  const code = usePairingCode(remote);
  const change = (setting: ChatSetting) =>
    api.changeChatSetting(session.id, setting).catch((e) => toast(errorMessage(e)));
  const turn = (on: boolean) => change({ kind: "remoteControl", value: on });
  const { url, pairing } = remote;
  if (remote.state === "off")
    return (
      <button
        onClick={() => turn(true)}
        aria-label="Turn on Remote Control"
        title={
          pairing
            ? "Turn on Remote Control, to continue this chat from the ChatGPT app"
            : "Turn on Remote Control, to continue this chat from claude.ai/code or the Claude app"
        }
        className={barButton}
      >
        <Smartphone size={11} />
      </button>
    );
  if (remote.state === "connecting" || (!pairing && !url))
    return (
      <span title="Remote Control is connecting…" className={clsx(barButton, "hover:bg-transparent hover:text-muted")}>
        <LoaderCircle size={11} className="animate-spin" />
      </span>
    );
  const warn = remote.state === (url ? "reconnecting" : "errored");
  const title = url
    ? warn
      ? "Remote Control lost its connection and is reconnecting."
      : `Remote Control is on: ${url}`
    : pairingTitle(warn, code);
  const items = url
    ? [
        { label: "Open on claude.ai", icon: <ExternalLink size={13} />, onSelect: () => openUrl(url) },
        { label: "Copy link", icon: <Copy size={13} />, onSelect: () => copy(url) },
      ]
    : [
        ...(code ? [{ label: `Copy pairing code ${code}`, icon: <Copy size={13} />, onSelect: () => copy(code) }] : []),
        {
          label: code ? "New pairing code" : "Pair a device…",
          icon: <KeyRound size={13} />,
          onSelect: () => change({ kind: "remotePairing" }),
        },
      ];
  return (
    <Menu
      trigger={(toggle) => (
        <button
          onClick={toggle}
          aria-label="Remote Control"
          title={copied ? "Copied" : title}
          className={clsx(barButton, "text-fg", code && "w-auto gap-1.5 px-2 font-mono text-[11px]")}
        >
          {copied ? <Check size={11} className="text-added" /> : <Smartphone size={11} />}
          {code}
          {!code && (
            <span className={clsx("absolute top-1 right-1.5 size-1.5 rounded-full", warn ? "bg-warn" : "bg-added")} />
          )}
        </button>
      )}
      items={[
        ...items,
        { label: "Turn off", icon: <PowerOff size={13} />, danger: true, onSelect: () => turn(false) },
      ]}
    />
  );
}

/** Copies the command that continues this conversation in the user's own terminal. */
export function CopyContinue({ session }: { session: SessionInfo }) {
  const { copied, copy: copyText } = useCopy();
  // Fetched ahead, so the click can write the clipboard while it still counts as one.
  const { data: command, error } = useQuery({
    queryKey: ["continueCommand", session.id],
    queryFn: () => api.sessionContinueCommand(session.id),
    staleTime: Infinity,
    retry: false,
  });
  function copy() {
    if (!command) {
      toast(error ? errorMessage(error) : "Not ready yet, try again in a moment");
      return;
    }
    copyText(command);
  }
  return (
    <button
      onClick={copy}
      aria-label="Copy command to continue elsewhere"
      title={
        copied
          ? "Copied"
          : "Copy the command that continues this conversation in your own terminal, where it ran. Close it in worki first, so only one Claude Code writes to it."
      }
      className={barButton}
    >
      {copied ? <Check size={11} className="text-added" /> : <Copy size={11} />}
    </button>
  );
}
