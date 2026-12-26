import clsx from "clsx";
import { ArrowUp, Mic, Paperclip, Square, X } from "lucide-react";
import { type SelectHTMLAttributes, useEffect, useMemo, useRef, useState } from "react";

import {
  api,
  type ChatAttachment,
  type ChatCommand,
  type ChatSetting,
  errorMessage,
  type ModelChoice,
  type SessionInfo,
} from "../lib/api";
import { useTauriEvent } from "../lib/events";
import { open as openDialog } from "../lib/native";
import { type Chat } from "../lib/chat";
import { definitionCommands, definitionMessage } from "../lib/definitionCommands";
import { useDictation } from "../lib/dictation";
import { canAutoFocus } from "../lib/narrow";
import { platform } from "../lib/platform";
import { useExperts, useWorkflows } from "../lib/queries";
import { useUi } from "../lib/store";
import { offers } from "../lib/transport";
import { PERMISSION_MODES } from "./AgentStatus";
import { ErrorText, Textarea } from "./ui";
import { BackgroundJobs } from "./ChatActivity";
import { type Permission } from "./ChatView";

/** The composer's unsent text survives a reload, which a phone gets on each unlock. */
const draftKey = (sessionId: string) => `worki-draft:${sessionId}`;

function matchingCommands(commands: ChatCommand[], text: string): ChatCommand[] {
  if (!/^[/$]\S*$/.test(text)) return [];
  const query = text.toLowerCase();
  return commands
    .filter((c) => c.trigger[0] === text[0] && c.trigger.toLowerCase().includes(query.slice(1)))
    .sort((a, b) => Number(!a.trigger.toLowerCase().startsWith(query)) - Number(!b.trigger.toLowerCase().startsWith(query)));
}

function CommandList({
  commands,
  picked,
  onPick,
  onChoose,
}: {
  commands: ChatCommand[];
  picked: number;
  onPick: (i: number) => void;
  onChoose: (c: ChatCommand) => void;
}) {
  const list = useRef<HTMLDivElement>(null);
  useEffect(() => {
    list.current?.children[picked]?.scrollIntoView({ block: "nearest" });
  }, [picked]);
  return (
    <div
      ref={list}
      data-overlay
      role="listbox"
      className="absolute right-0 bottom-full left-0 z-20 mb-1.5 max-h-72 overflow-y-auto rounded-lg border border-line bg-elevated p-1 shadow-lg"
    >
      {commands.map((c, i) => (
        <div
          key={c.trigger}
          role="option"
          aria-selected={i === picked}
          onMouseEnter={() => onPick(i)}
          onMouseDown={(e) => {
            e.preventDefault();
            onChoose(c);
          }}
          className={clsx("flex cursor-default items-baseline gap-2 rounded-md px-2 py-1 fs-chat-xs", i === picked && "bg-selected")}
        >
          <span className="shrink-0 font-mono text-fg">{c.trigger}</span>
          {c.argumentHint && <span className="shrink-0 font-mono text-faint">{c.argumentHint}</span>}
          {c.description && <span className="min-w-0 truncate text-muted">{c.description}</span>}
        </div>
      ))}
    </div>
  );
}

interface Pending {
  id: number;
  name: string;
  attachment: ChatAttachment;
  /** Data URL of a pasted image, for its thumbnail. */
  preview: string | null;
}

let nextPending = 0;

/** The largest image Claude's API takes. */
const MAX_IMAGE = 5 * 1024 * 1024;

function readImage(file: File): Promise<Pending> {
  return new Promise((resolve, reject) => {
    if (file.size > MAX_IMAGE) {
      reject(new Error(`${file.name || "The pasted image"} is too large to attach (images can be up to 5 MB)`));
      return;
    }
    const reader = new FileReader();
    reader.onerror = () => reject(reader.error);
    reader.onload = () => {
      const url = String(reader.result);
      resolve({
        id: nextPending++,
        name: file.name || "Pasted image",
        attachment: { kind: "image", name: file.name || "pasted image", mediaType: file.type, data: url.slice(url.indexOf(",") + 1) },
        preview: url,
      });
    };
    reader.readAsDataURL(file);
  });
}

export function Composer({
  session,
  projectId,
  chat,
  onSend,
}: {
  session: SessionInfo;
  projectId: string;
  chat: Chat;
  onSend: () => void;
}) {
  const [text, setText] = useState(() => localStorage.getItem(draftKey(session.id)) ?? "");
  useEffect(() => {
    if (text) localStorage.setItem(draftKey(session.id), text);
    else localStorage.removeItem(draftKey(session.id));
  }, [session.id, text]);
  const [attached, setAttached] = useState<Pending[]>([]);
  const [sending, setSending] = useState(false);
  const [error, setError] = useState<string | null>(null);
  const input = useRef<HTMLTextAreaElement>(null);
  useEffect(() => {
    if (canAutoFocus()) input.current?.focus();
  }, [session.id]);
  const ready = !!text.trim() || attached.length > 0;
  const busy = session.activity !== "idle";
  const suggestion = !busy && !text && attached.length === 0 ? chat.suggestion : null;
  const [dismissed, setDismissed] = useState<string | null>(null);
  const [picked, setPicked] = useState(0);
  const { data: experts = [] } = useExperts();
  const { data: workflows = [] } = useWorkflows();
  const allCommands = useMemo(
    () => [...chat.commands, ...definitionCommands(experts, workflows)],
    [chat.commands, experts, workflows],
  );
  const commands = text !== dismissed ? matchingCommands(allCommands, text) : [];
  const highlighted = Math.min(picked, commands.length - 1);
  const choose = (command: ChatCommand) => {
    setText(`${command.trigger} `);
    input.current?.focus();
  };

  const dictation = useDictation(text, setText, setError);

  async function send() {
    if (!ready || sending) return;
    dictation.cancel();
    setError(null);
    setSending(true);
    try {
      const message = definitionMessage(text.trim(), experts, workflows) ?? text.trim();
      await api.sendChatMessage(session.id, message, attached.map((a) => a.attachment));
      setText("");
      setAttached([]);
      onSend();
    } catch (e) {
      setError(errorMessage(e));
    } finally {
      setSending(false);
    }
  }

  async function pick() {
    const picked = await openDialog({ multiple: true, title: "Attach files" }).catch(() => null);
    attachFiles(Array.isArray(picked) ? picked : picked ? [picked] : []);
  }

  function attachFiles(paths: string[]) {
    setAttached((a) => [
      ...a,
      ...paths.map((path) => ({
        id: nextPending++,
        name: path.split("/").pop() ?? path,
        attachment: { kind: "file" as const, path },
        preview: null,
      })),
    ]);
    input.current?.focus();
  }

  async function paste(e: React.ClipboardEvent) {
    const images = [...e.clipboardData.files].filter((f) => f.type.startsWith("image/"));
    if (images.length === 0) return;
    e.preventDefault();
    try {
      const read = await Promise.all(images.map(readImage));
      setAttached((a) => [...a, ...read]);
    } catch (err) {
      setError(errorMessage(err));
    }
  }

  const [dropping, setDropping] = useState(false);
  useTauriEvent("drag-drop", (drop) => {
    const chat = input.current?.closest("[data-chat]");
    const at = drop.position;
    const over = !!at && !!chat?.contains(document.elementFromPoint(at.x / devicePixelRatio, at.y / devicePixelRatio));
    setDropping(over && drop.type !== "drop");
    if (over && drop.type === "drop") attachFiles(drop.paths);
  });

  const stop = () => api.interruptChat(session.id).catch((e) => setError(errorMessage(e)));
  const stopJobs = (ids: string[]) => api.stopChatTasks(session.id, ids).catch((e) => setError(errorMessage(e)));
  const hasJobs = chat.background.length > 0;
  const stopAll = () => {
    if (busy) stop();
    if (hasJobs) stopJobs(chat.background.map((t) => t.id));
  };
  const stopAllRef = useRef(stopAll);
  stopAllRef.current = stopAll;
  const canStop = busy || hasJobs;
  useEffect(() => {
    if (!canStop) return;
    const onKey = (e: KeyboardEvent) => {
      // Dialogs, menus and full-window visuals close on Esc themselves.
      if (e.key !== "Escape" || document.querySelector("[data-overlay]")) return;
      const focus = document.activeElement;
      if (focus && focus !== document.body && !input.current?.closest("[data-chat]")?.contains(focus)) return;
      e.preventDefault();
      stopAllRef.current();
    };
    // Capture phase: overlays close on Esc before the event would reach a bubbling listener.
    window.addEventListener("keydown", onKey, true);
    return () => window.removeEventListener("keydown", onKey, true);
  }, [canStop]);

  return (
    <div className="shrink-0 border-t border-line px-5 py-3">
      <div className="mx-auto flex max-w-5xl flex-col gap-1.5">
        {hasJobs && <BackgroundJobs tasks={chat.background} onStop={stopJobs} />}
        <div
          className={clsx(
            "relative flex flex-col gap-1.5 rounded-lg border bg-panel px-2 py-1.5 focus-within:border-accent",
            dropping ? "border-accent bg-accent/10" : "border-line",
          )}
        >
          {commands.length > 0 && (
            <CommandList commands={commands} picked={highlighted} onPick={setPicked} onChoose={choose} />
          )}
          {attached.length > 0 && (
            <div className="flex flex-wrap gap-1.5 px-1 pt-0.5">
              {attached.map((a) => (
                <span key={a.id} className="flex items-center gap-1.5 rounded-md border border-line bg-elevated py-0.5 pr-1 pl-1.5 fs-chat-xs">
                  {a.preview ? <img src={a.preview} alt="" className="size-5 rounded object-cover" /> : <Paperclip size={11} className="text-muted" />}
                  <span className="max-w-40 truncate">{a.name}</span>
                  <button
                    aria-label={`Remove ${a.name}`}
                    onClick={() => setAttached((all) => all.filter((x) => x.id !== a.id))}
                    className="flex size-4 items-center justify-center rounded text-muted hover:bg-hover hover:text-fg"
                  >
                    <X size={10} />
                  </button>
                </span>
              ))}
            </div>
          )}
        <div className="flex items-end gap-2">
          <div className={lineBox}>
            <button
              onClick={pick}
              title="Attach files (or drop or paste them)"
              className="flex size-7 shrink-0 items-center justify-center rounded-md text-muted hover:bg-hover hover:text-fg"
            >
              <Paperclip size={14} />
            </button>
            {platform.dictation && offers("start_dictation") && (
              <button
                onClick={() => {
                  dictation.toggle();
                  input.current?.focus();
                }}
                title={dictation.listening ? "Stop dictating" : "Dictate"}
                aria-pressed={dictation.listening}
                className={clsx(
                  "flex size-7 shrink-0 items-center justify-center rounded-md",
                  dictation.listening ? "animate-pulse bg-red-500/15 text-red-500" : "text-muted hover:bg-hover hover:text-fg",
                )}
              >
                <Mic size={14} />
              </button>
            )}
          </div>
          <Textarea
            ref={input}
            rows={1}
            maxRows={10}
            value={text}
            onChange={(e) => {
              setText(e.target.value);
              setPicked(0);
            }}
            onPaste={paste}
            onKeyDown={(e) => {
              if (commands.length > 0 && !e.nativeEvent.isComposing) {
                const move = { ArrowDown: 1, ArrowUp: -1 }[e.key];
                if (move) {
                  e.preventDefault();
                  setPicked((highlighted + move + commands.length) % commands.length);
                  return;
                }
                const command = commands[highlighted];
                if (e.key === "Tab" || (e.key === "Enter" && !e.shiftKey && command.trigger !== text)) {
                  e.preventDefault();
                  choose(command);
                  return;
                }
                if (e.key === "Escape") {
                  setDismissed(text);
                  return;
                }
              }
              if (suggestion && (e.key === "Tab" || e.key === "ArrowRight") && !e.shiftKey) {
                e.preventDefault();
                setText(suggestion);
                return;
              }
              if (e.key === "Enter" && !e.shiftKey && !e.nativeEvent.isComposing) {
                e.preventDefault();
                send();
              }
            }}
            placeholder={suggestion ?? (busy ? "Add to what the agent is doing…" : `Message ${session.title}`)}
            className="flex-1 border-transparent! bg-transparent px-1 font-sans fs-chat! outline-none!"
          />
          {suggestion && (
            <div className={lineBox}>
              <button
                onClick={() => {
                  setText(suggestion);
                  input.current?.focus();
                }}
                title="Use the suggested prompt (Tab)"
                className="rounded border border-line px-1 font-sans fs-chat-xs text-faint hover:text-fg"
              >
                {canAutoFocus() ? "Tab" : "Use"}
              </button>
            </div>
          )}
          <div className={lineBox}>
            {busy && !ready ? (
              <button
                onClick={stopAll}
                title={hasJobs ? "Stop, including background jobs (Esc)" : "Stop (Esc)"}
                className="flex size-7 shrink-0 items-center justify-center rounded-md bg-fg text-panel hover:opacity-80"
              >
                <Square size={11} fill="currentColor" />
              </button>
            ) : (
              <button
                onClick={send}
                disabled={!ready || sending}
                title="Send (Enter)"
                className="flex size-7 shrink-0 items-center justify-center rounded-md bg-accent text-accent-fg hover:brightness-110 disabled:opacity-40"
              >
                <ArrowUp size={14} />
              </button>
            )}
          </div>
        </div>
        </div>
        <Settings session={session} projectId={projectId} chat={chat} onError={setError} />
        <ErrorText>{error}</ErrorText>
      </div>
    </div>
  );
}

/** One line of the prompt field: the same padding, border and line height, so its buttons stay centred on the last line. */
const lineBox = "box-content flex h-[1lh] shrink-0 items-center border border-transparent py-2 text-xs fs-chat";

/** The model, permission mode and effort the agent runs with, switchable mid-conversation. */
/** Chats the remembered permission mode was applied to; only once, so the agent can still change it. */
const startedInRememberedMode = new Set<string>();

function Settings({
  session,
  projectId,
  chat,
  onError,
}: {
  session: SessionInfo;
  projectId: string;
  chat: Chat;
  onError: (e: string | null) => void;
}) {
  const [pickedModel, setPickedModel] = useState<string | null>(null);
  const { settings, options } = chat;
  const profileId = session.profileId;
  const remembered = useUi((s) => (profileId ? s.permissionModes[projectId]?.[profileId] : undefined));
  const setPermissionMode = useUi((s) => s.setPermissionMode);
  const mode = settings?.permissionMode;
  const modes = options?.permissionModes;
  useEffect(() => {
    if (!mode || !modes || startedInRememberedMode.has(session.id)) return;
    startedInRememberedMode.add(session.id);
    if (remembered && remembered !== mode && modes.includes(remembered))
      api.changeChatSetting(session.id, { kind: "permissionMode", value: remembered }).catch((e) => onError(errorMessage(e)));
  }, [session.id, mode, modes, remembered, onError]);
  const rememberAgentOptions = useUi((s) => s.rememberAgentOptions);
  useEffect(() => {
    const known = profileId && useUi.getState().agentOptions[profileId];
    if (profileId && options && JSON.stringify(known) !== JSON.stringify(options)) {
      rememberAgentOptions(profileId, options);
    }
  }, [profileId, options, rememberAgentOptions]);
  if (!settings || !options) return null;

  const models = options.models;
  const fallback = models.find((m) => m.value === "default");
  // Before its first turn the agent hasn't said which model it runs; that's its default.
  const current = settings.model
    ? (models.find((m) => m.value === pickedModel && m.model === settings.model) ??
      models.find((m) => m.model === settings.model && m.value !== "default") ??
      models.find((m) => m.model === settings.model))
    : (models.find((m) => m.value === pickedModel) ?? fallback);
  const label = (m: ModelChoice) => {
    if (m.value !== "default") return m === fallback ? m.label : `${m.label}${m.model && m.model === fallback?.model ? " (default)" : ""}`;
    const named = models.find((o) => o.value !== "default" && o.model === m.model);
    return `Default (${named?.label ?? m.model ?? "recommended"})`;
  };
  // A level the selected model doesn't have (after switching models) falls back to its default.
  const effort = settings.effort && current?.effortLevels.includes(settings.effort) ? settings.effort : "";
  const change = (setting: ChatSetting) => {
    onError(null);
    if (setting.kind === "permissionMode" && profileId) setPermissionMode(projectId, profileId, setting.value);
    api.changeChatSetting(session.id, setting).catch((e) => onError(errorMessage(e)));
  };
  return (
    <div className="flex flex-wrap items-center justify-end gap-1">
      <SettingSelect
        title="Model"
        shown={current ? label(current) : (settings.model ?? "Model")}
        value={current?.value ?? ""}
        onChange={(e) => {
          setPickedModel(e.target.value);
          change({ kind: "model", value: e.target.value });
        }}
      >
        {!current && <option value="">{settings.model ?? "Model"}</option>}
        {models.map((m) => (
          <option key={m.value} value={m.value} title={m.description ?? undefined}>
            {label(m)}
          </option>
        ))}
      </SettingSelect>
      {current && current.effortLevels.length > 0 && (
        <SettingSelect
          title="Effort"
          shown={effort ? `${effort} effort` : "Default effort"}
          value={effort}
          onChange={(e) => change({ kind: "effort", value: e.target.value })}
        >
          {!effort && <option value="">Default effort</option>}
          {current.effortLevels.map((level) => (
            <option key={level} value={level}>
              {level} effort
            </option>
          ))}
        </SettingSelect>
      )}
      <SettingSelect
        title="Permissions"
        shown={settings.permissionMode ? (PERMISSION_MODES[settings.permissionMode] ?? settings.permissionMode) : "Permissions"}
        value={settings.permissionMode ?? ""}
        onChange={(e) => change({ kind: "permissionMode", value: e.target.value })}
      >
        {settings.permissionMode && !options.permissionModes.includes(settings.permissionMode) && (
          <option value={settings.permissionMode}>
            {PERMISSION_MODES[settings.permissionMode] ?? settings.permissionMode}
          </option>
        )}
        {options.permissionModes.map((mode) => (
          <option key={mode} value={mode}>
            {PERMISSION_MODES[mode] ?? mode}
          </option>
        ))}
      </SettingSelect>
    </div>
  );
}

/** A select as wide as its current label, which a native select can't be: it's sized to its longest option. */
export function resolvedLabel(item: Permission) {
  if (item.state === "elsewhere") return "Answered elsewhere";
  const allowed = item.state === "allowed";
  if (item.questions.length > 0) return allowed ? "Answered" : "Not answered";
  return `${allowed ? "Allowed" : "Denied"} ${item.tool}`;
}

function SettingSelect({ shown, title, ...props }: SelectHTMLAttributes<HTMLSelectElement> & { shown: string }) {
  return (
    <label
      title={title}
      className="relative flex h-6 max-w-64 min-w-0 cursor-pointer items-center rounded-md px-2 fs-chat-xs text-muted hover:bg-hover hover:text-fg has-[:focus-visible]:ring-1 has-[:focus-visible]:ring-accent"
    >
      <span className="truncate">{shown}</span>
      <select {...props} aria-label={title} className="absolute inset-0 cursor-pointer appearance-none opacity-0" />
    </label>
  );
}
