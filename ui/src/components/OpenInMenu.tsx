import { AppWindow, ChevronDown, Settings2 } from "lucide-react";
import { useRef, useState } from "react";

import { api, defaultOpener, errorMessage, type OpenerApp } from "../lib/api";
import { useAppIcon, useOpenerSettings } from "../lib/queries";
import { useUi } from "../lib/store";
import { toast } from "../lib/toast";
import { offers } from "../lib/transport";
import { below, FloatingPanel } from "./Floating";
import { RemoteOpenInMenu } from "./RemoteOpenIn";

export function AppIcon({ app, size = 16 }: { app: OpenerApp; size?: number }) {
  const { data: icon } = useAppIcon(app.path);
  return icon ? (
    <img src={icon} alt="" width={size} height={size} className="shrink-0" draggable={false} />
  ) : (
    <AppWindow size={size - 2} className="shrink-0 text-muted" />
  );
}

/**
 * Split button: opens the worktree in the default app, with `file` (relative to it) open in
 * editors; the arrow lists all configured apps.
 */
export function OpenInMenu({ path, file }: { path: string; file?: string | null }) {
  return offers("open_in_app") ? <AppOpenInMenu path={path} file={file} /> : <RemoteOpenInMenu path={path} />;
}

function AppOpenInMenu({ path, file }: { path: string; file?: string | null }) {
  const { data: settings } = useOpenerSettings();
  const openDialog = useUi((s) => s.openDialog);
  const [anchor, setAnchor] = useState<DOMRect | null>(null);
  const ref = useRef<HTMLDivElement>(null);
  const close = () => setAnchor(null);

  const apps = settings?.apps ?? [];
  const primary = defaultOpener(settings);

  async function openWith(app: OpenerApp) {
    close();
    try {
      await api.openInApp(app.path, path, file);
    } catch (e) {
      toast(`Couldn't open in ${app.name}: ${errorMessage(e)}`);
    }
  }

  return (
    <div ref={ref}>
      <div className="flex h-7 items-center rounded-md border border-line bg-elevated">
        <button
          onClick={() => (primary ? openWith(primary) : openDialog({ kind: "settings", tab: "openIn" }))}
          title={
            primary
              ? `Open ${file ? file.split("/").pop() : "worktree"} in ${primary.name}`
              : "Choose apps to open worktrees in"
          }
          className="flex h-full items-center gap-1.5 rounded-l-md pr-1.5 pl-2 text-xs hover:bg-hover"
        >
          {primary ? <AppIcon app={primary} /> : <AppWindow size={14} className="text-muted" />}
          <span className="max-w-28 truncate">{primary ? primary.name : "Open in…"}</span>
        </button>
        <button
          onClick={() => setAnchor((a) => (a ? null : (ref.current?.getBoundingClientRect() ?? null)))}
          aria-label="Choose app"
          className="flex h-full items-center rounded-r-md border-l border-line px-1 text-muted hover:bg-hover hover:text-fg"
        >
          <ChevronDown size={13} />
        </button>
      </div>
      {anchor && (
        <FloatingPanel owner={ref} place={below(anchor)} onClose={close} className="min-w-52 rounded-lg border border-line bg-elevated p-1 shadow-xl">
          {apps.map((app) => (
            <button
              key={app.id}
              onClick={() => openWith(app)}
              className="flex w-full items-center gap-2 rounded-md px-2 py-1.5 text-left text-[13px] hover:bg-accent hover:text-accent-fg"
            >
              <AppIcon app={app} />
              {app.name}
            </button>
          ))}
          {apps.length > 0 && <div className="my-1 border-t border-line" />}
          <button
            onClick={() => {
              close();
              openDialog({ kind: "settings", tab: "openIn" });
            }}
            className="flex w-full items-center gap-2 rounded-md px-2 py-1.5 text-left text-[13px] text-muted hover:bg-accent hover:text-accent-fg"
          >
            <Settings2 size={14} />
            Manage apps…
          </button>
        </FloatingPanel>
      )}
    </div>
  );
}
