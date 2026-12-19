import { useQueryClient } from "@tanstack/react-query";
import { KeyRound, Plus, Trash2 } from "lucide-react";
import { useState } from "react";

import { accountsOf, api, errorMessage } from "../lib/api";
import { keys, useAgentSettings, useRefreshSecrets, useSecretStatus } from "../lib/queries";
import { Button, Checkbox, ErrorText, IconButton, Input } from "./ui";
import { platform } from "../lib/platform";

/** The environment variables in `scope` ("global", or "project:<id>"): plain ones in the settings,
 * secret ones with their values in the Keychain. Saved immediately. */
export function VariablesEditor({ scope }: { scope: string }) {
  const { data: settings } = useAgentSettings();
  const secretNames = settings?.secrets[scope] ?? [];
  const plain = settings?.variables[scope] ?? {};
  const { data: status = [] } = useSecretStatus(scope, secretNames);
  const stored = new Set(status.filter(([, ok]) => ok).map(([n]) => n));
  const accounts = accountsOf(settings, "claude").length > 0;
  const rows = [
    ...secretNames.map((name) => ({ name, secret: true, value: null })),
    ...Object.entries(plain).map(([name, value]) => ({ name, secret: false, value })),
  ].sort((a, b) => a.name.localeCompare(b.name));

  const [name, setName] = useState("");
  const [value, setValue] = useState("");
  const [secret, setSecret] = useState(true);
  const [error, setError] = useState<string | null>(null);

  const refreshSecrets = useRefreshSecrets();
  const qc = useQueryClient();
  const refresh = (wasSecret: boolean) =>
    wasSecret ? refreshSecrets() : qc.invalidateQueries({ queryKey: keys.agentSettings });

  async function save() {
    setError(null);
    if (!/^[A-Za-z_][A-Za-z0-9_]*$/.test(name)) return setError("Use an environment variable name, e.g. GH_TOKEN.");
    if (secret && !value) return setError("Enter a value.");
    try {
      await (secret ? api.setSecret(scope, name, value) : api.setVariable(scope, name, value));
      setName("");
      setValue("");
      setSecret(true);
      await refresh(secret || secretNames.includes(name));
    } catch (e) {
      setError(errorMessage(e));
    }
  }

  async function remove(row: { name: string; secret: boolean }) {
    try {
      await (row.secret ? api.deleteSecret(scope, row.name) : api.deleteVariable(scope, row.name));
      await refresh(row.secret);
    } catch (e) {
      setError(errorMessage(e));
    }
  }

  function edit(n: string, v: string) {
    setName(n);
    setValue(v);
    setSecret(false);
  }

  return (
    <div className="flex flex-col gap-3">
      {rows.length > 0 && (
        <div className="flex flex-col divide-y divide-line rounded-lg border border-line bg-panel">
          {rows.map((row) => (
            <div key={row.name} className="flex flex-col gap-0.5 py-1.5 pr-1.5 pl-3">
              <div className="flex items-center gap-2">
                <div className="flex min-w-0 flex-1 items-center gap-2 max-md:flex-col max-md:items-stretch max-md:gap-0.5 max-md:py-1">
                  <span className="w-48 shrink-0 truncate font-mono text-[13px] font-medium text-fg max-md:w-full">{row.name}</span>
                  {row.secret ? (
                    <span className="flex flex-1 items-center gap-1.5 text-xs text-muted">
                      <KeyRound size={12} />
                      {stored.has(row.name) ? `Secret, in the ${platform.vault}` : "Secret, no value"}
                    </span>
                  ) : (
                    <button
                      onClick={() => edit(row.name, row.value ?? "")}
                      title="Click to change"
                      className="min-w-0 flex-1 truncate text-left font-mono text-[13px] text-muted hover:text-fg"
                    >
                      {row.value || <span className="text-faint">(empty)</span>}
                    </button>
                  )}
                </div>
                <IconButton label={`Remove ${row.name}`} onClick={() => remove(row)}>
                  <Trash2 size={13} />
                </IconButton>
              </div>
              {row.name === SIGN_IN_TOKEN && accounts && <AccountTokenNote />}
            </div>
          ))}
        </div>
      )}
      <div className="grid grid-cols-[192px_1fr_auto_auto] items-center gap-2 max-md:grid-cols-[1fr_auto] max-md:*:[input]:col-span-2">
        <Input
          value={name}
          onChange={(e) => setName(e.target.value.trim())}
          placeholder="New name"
          className="font-mono text-xs"
        />
        <Input
          type={secret ? "password" : "text"}
          value={value}
          onChange={(e) => setValue(e.target.value)}
          placeholder="Value"
          className={secret ? undefined : "font-mono text-xs"}
        />
        <Checkbox checked={secret} onChange={setSecret}>
          <span className="text-[13px]">Secret</span>
        </Checkbox>
        <Button onClick={save} disabled={!name || (secret && !value)}>
          <Plus size={13} />
          {rows.some((r) => r.name === name) ? "Replace" : "Add"}
        </Button>
      </div>
      {name === SIGN_IN_TOKEN && accounts && !secretNames.includes(name) && <AccountTokenNote />}
      <ErrorText>{error}</ErrorText>
    </div>
  );
}

const SIGN_IN_TOKEN = "CLAUDE_CODE_OAUTH_TOKEN";

function AccountTokenNote() {
  return (
    <p className="text-xs text-faint">
      Claude Code sessions of projects with an account in Docker (sbx), Docker, Podman or Apple containers sign in with the account
      instead.
    </p>
  );
}
