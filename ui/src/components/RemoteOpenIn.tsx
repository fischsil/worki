import { AppWindow, ChevronDown, Copy, Settings2 } from "lucide-react";
import { useRef, useState } from "react";

import { useUi } from "../lib/store";
import { toast } from "../lib/toast";
import { Field, Input, SettingsSection, useDismiss } from "./ui";

/** Editors that open a folder on an SSH host from a link, as `worki-server`'s browser can't start apps. */
const EDITORS = [
  { id: "vscode", name: "VS Code" },
  { id: "cursor", name: "Cursor" },
] as const;

type EditorId = (typeof EDITORS)[number]["id"];

const HOST_KEY = "worki-ssh-host";
const EDITOR_KEY = "worki-editor";

/** The SSH host this laptop reaches worki's server by, as named in its `~/.ssh/config`. */
const savedHost = () => localStorage.getItem(HOST_KEY) ?? "";
const savedEditor = (): EditorId => (localStorage.getItem(EDITOR_KEY) === "cursor" ? "cursor" : "vscode");

const editorUrl = (editor: EditorId, host: string, path: string) =>
  `${editor}://vscode-remote/ssh-remote+${encodeURIComponent(host)}${encodeURI(path)}`;

const shellQuote = (text: string) => `'${text.replaceAll("'", `'\\''`)}'`;

async function copy(text: string, what: string) {
  try {
    await navigator.clipboard.writeText(text);
    toast(`Copied ${what}`);
  } catch {
    window.prompt(`Copy ${what}`, text);
  }
}

/** "Open in" for a browser: editor links that connect over SSH, and the path to copy. */
export function RemoteOpenInMenu({ path }: { path: string }) {
  const openDialog = useUi((s) => s.openDialog);
  const [open, setOpen] = useState(false);
  const ref = useRef<HTMLDivElement>(null);
  useDismiss(ref, open, () => setOpen(false));
  const primary = EDITORS.find((e) => e.id === savedEditor())!;
  const settings = () => openDialog({ kind: "settings", tab: "openIn" });

  function openWith(editor: EditorId) {
    setOpen(false);
    const host = savedHost();
    if (!host) return settings();
    window.location.assign(editorUrl(editor, host, path));
  }

  const item = "flex w-full items-center gap-2 whitespace-nowrap rounded-md px-2 py-1.5 text-left text-[13px] hover:bg-accent hover:text-accent-fg";
  return (
    <div ref={ref} className="relative">
      <div className="flex h-7 items-center rounded-md border border-line bg-elevated">
        <button
          onClick={() => openWith(primary.id)}
          title={`Open worktree in ${primary.name} over SSH`}
          className="flex h-full items-center gap-1.5 rounded-l-md pr-1.5 pl-2 text-xs hover:bg-hover"
        >
          <AppWindow size={14} className="text-muted" />
          <span className="max-w-28 truncate">{primary.name}</span>
        </button>
        <button
          onClick={() => setOpen((o) => !o)}
          aria-label="Choose editor"
          className="flex h-full items-center rounded-r-md border-l border-line px-1 text-muted hover:bg-hover hover:text-fg"
        >
          <ChevronDown size={13} />
        </button>
      </div>
      {open && (
        <div className="absolute right-0 z-40 mt-1 min-w-52 rounded-lg border border-line bg-elevated p-1 shadow-xl">
          {EDITORS.map((editor) => (
            <button key={editor.id} onClick={() => openWith(editor.id)} className={item}>
              <AppWindow size={14} />
              {editor.name}
            </button>
          ))}
          <div className="my-1 border-t border-line" />
          <button onClick={() => (setOpen(false), copy(path, "path"))} className={item}>
            <Copy size={14} />
            Copy path
          </button>
          <button
            onClick={() => (setOpen(false), copy(`ssh -t ${savedHost() || "<host>"} ${shellQuote(`cd ${shellQuote(path)} && exec $SHELL -l`)}`, "SSH command"))}
            className={item}
          >
            <Copy size={14} />
            Copy SSH command
          </button>
          <div className="my-1 border-t border-line" />
          <button onClick={() => (setOpen(false), settings())} className={`${item} text-muted`}>
            <Settings2 size={14} />
            SSH host and editor…
          </button>
        </div>
      )}
    </div>
  );
}

/** Settings for {@link RemoteOpenInMenu}, kept in this browser. */
export function RemoteOpenInSettings() {
  const [host, setHost] = useState(savedHost);
  const [editor, setEditor] = useState(savedEditor);
  return (
    <SettingsSection
      title="Open in"
      info="This browser can't start apps. Editors open worktrees over SSH instead, so this computer needs SSH access to worki's server."
    >
      <div className="flex flex-col gap-3">
        <Field label="SSH host" note="The server's name in this computer's ~/.ssh/config, or user@host.">
          <Input
            value={host}
            placeholder={location.hostname}
            onChange={(e) => {
              setHost(e.target.value);
              localStorage.setItem(HOST_KEY, e.target.value.trim());
            }}
          />
        </Field>
        <Field label="Editor">
          <div className="flex gap-4">
            {EDITORS.map((e) => (
              <label key={e.id} className="flex items-center gap-1.5 text-[13px]">
                <input
                  type="radio"
                  name="editor"
                  className="accent-[var(--accent)]"
                  checked={editor === e.id}
                  onChange={() => {
                    setEditor(e.id);
                    localStorage.setItem(EDITOR_KEY, e.id);
                  }}
                />
                {e.name}
              </label>
            ))}
          </div>
        </Field>
      </div>
    </SettingsSection>
  );
}
