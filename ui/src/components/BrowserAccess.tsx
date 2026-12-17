import { useQuery, useQueryClient } from "@tanstack/react-query";
import { Check, Copy } from "lucide-react";
import { useState } from "react";

import { api, errorMessage } from "../lib/api";
import { useTauriEvent } from "../lib/events";
import { keys } from "../lib/queries";
import { useCopy } from "../lib/useCopy";
import { Button, Checkbox, ErrorText, Group } from "./ui";

/** Lets a browser on this computer use the desktop app, with the same live sessions. */
export function BrowserAccess() {
  const qc = useQueryClient();
  const { data: link = null } = useQuery({ queryKey: keys.browserAccess, queryFn: api.browserAccess });
  const { data: remote = false } = useQuery({ queryKey: keys.browserRemote, queryFn: api.browserRemote });
  const [error, setError] = useState<string | null>(null);
  const { copied, copy } = useCopy();
  useTauriEvent("browser-access-changed", (next) => qc.setQueryData(keys.browserAccess, next));

  async function set(on: boolean) {
    setError(null);
    try {
      await api.setBrowserAccess(on);
    } catch (e) {
      setError(errorMessage(e));
    }
  }

  async function setRemote(on: boolean) {
    setError(null);
    try {
      await api.setBrowserRemote(on);
    } catch (e) {
      setError(errorMessage(e));
    }
    qc.invalidateQueries({ queryKey: keys.browserRemote });
  }

  return (
    <Group title="Browser access">
      <Checkbox
        checked={link !== null}
        onChange={set}
        hint="Serves worki to browsers on this computer. From another computer, forward the link's port with ssh -L, or allow remote connections below. The link holds the sign-in token: share it like a password. Native dialogs, Open in apps and dictation stay in this window."
      >
        <span className="text-[13px]">Let browsers use worki</span>
      </Checkbox>
      <Checkbox
        checked={remote}
        onChange={setRemote}
        hint="Listens on every network interface, not only on this computer. The connection is plain HTTP: use it only over an encrypted network such as Tailscale or a VPN. On the other computer, open the link with this computer's Tailscale name or address in place of 127.0.0.1."
      >
        <span className="text-[13px]">Allow remote connections</span>
      </Checkbox>
      {link && (
        <div className="flex items-center gap-2">
          <code className="min-w-0 truncate rounded bg-hover px-2 py-1 font-mono text-[11px] text-muted">{link}</code>
          <Button onClick={() => copy(link)}>
            {copied ? <Check size={12} /> : <Copy size={12} />}
            Copy link
          </Button>
        </div>
      )}
      <ErrorText>{error}</ErrorText>
    </Group>
  );
}
