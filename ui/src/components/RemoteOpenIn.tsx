import { AppWindow, ChevronDown, Copy, Settings2 } from "lucide-react";

import { useUi } from "../lib/store";
import { toast } from "../lib/toast";
import { copyText } from "../lib/useCopy";
import { Field, Input, SettingsSection } from "./ui";
import { Menu } from "./Menu";

/** Editors that open a folder on an SSH host from a link, as a browser can't start apps. */
const EDITORS = [
  { id: "vscode", name: "VS Code" },
  { id: "cursor", name: "Cursor" },
] as const;

const editorUrl = (editor: string, host: string, path: string) =>
  `${editor}://vscode-remote/ssh-remote+${encodeURIComponent(host)}${encodeURI(path)}`;

const shellQuote = (text: string) => `'${text.replaceAll("'", `'\\''`)}'`;

const copy = (text: string, what: string) => copyText(text).then((copied) => copied && toast(`Copied ${what}`, "info"));

/** "Open in" for a browser: editor links that connect over SSH, and the path to copy. */
export function RemoteOpenInMenu({ path }: { path: string }) {
  const sshHost = useUi((s) => s.sshHost);
  const editor = useUi((s) => s.editor);
  const openDialog = useUi((s) => s.openDialog);
  const primary = EDITORS.find((e) => e.id === editor) ?? EDITORS[0];
  const settings = () => openDialog({ kind: "settings", tab: "openIn" });
  const openWith = (id: string) => (sshHost ? window.location.assign(editorUrl(id, sshHost, path)) : settings());

  return (
    <Menu
      trigger={(toggle) => (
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
            onClick={toggle}
            aria-label="Choose editor"
            className="flex h-full items-center rounded-r-md border-l border-line px-1 text-muted hover:bg-hover hover:text-fg"
          >
            <ChevronDown size={13} />
          </button>
        </div>
      )}
      items={[
        ...EDITORS.map((e) => ({ label: e.name, icon: <AppWindow size={14} />, onSelect: () => openWith(e.id) })),
        { label: "Copy path", icon: <Copy size={14} />, onSelect: () => copy(path, "path") },
        {
          label: "Copy SSH command",
          icon: <Copy size={14} />,
          onSelect: () =>
            copy(`ssh -t ${sshHost || "<host>"} ${shellQuote(`cd ${shellQuote(path)} && exec $SHELL -l`)}`, "SSH command"),
        },
        { label: "SSH host and editor…", icon: <Settings2 size={14} />, onSelect: settings },
      ]}
    />
  );
}

/** Settings for {@link RemoteOpenInMenu}, kept in this browser. */
export function RemoteOpenInSettings() {
  const sshHost = useUi((s) => s.sshHost);
  const setSshHost = useUi((s) => s.setSshHost);
  const editor = useUi((s) => s.editor);
  const setEditor = useUi((s) => s.setEditor);
  return (
    <SettingsSection
      title="Open in"
      info="This browser can't start apps. Editors open worktrees over SSH instead, so this computer needs SSH access to worki's server."
    >
      <div className="flex flex-col gap-3">
        <Field label="SSH host" note="The server's name in this computer's ~/.ssh/config, or user@host.">
          <Input value={sshHost} placeholder={location.hostname} onChange={(e) => setSshHost(e.target.value.trim())} />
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
                  onChange={() => setEditor(e.id)}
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
