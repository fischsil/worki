import { useQueryClient } from "@tanstack/react-query";
import { message } from "../lib/native";
import { openUrl } from "../lib/native";
import clsx from "clsx";
import { ExternalLink, LoaderCircle, Plus, Trash2, UserRound } from "lucide-react";
import { type ReactNode, useEffect, useRef, useState } from "react";

import {
  type AccountAgent,
  type AccountPlace,
  accountsOf,
  agentTitle,
  builtInAgents,
  type AgentAccount,
  api,
  errorMessage,
  loginSharers,
  usedAccountOf,
  type LoginEvent,
} from "../lib/api";
import { platform } from "../lib/platform";
import { keys, useAgentSettings, useProjects, useSaveAgentSettings } from "../lib/queries";
import { AgentIcon } from "./AgentIcon";
import {
  Button,
  DefaultMark,
  ErrorText,
  Field,
  Group,
  IconButton,
  InfoTip,
  Input,
  ListCard,
  Select,
  SharedBadge,
} from "./ui";
import { NestedDialog } from "./Dialog";

/** What an agent's account lists and pickers say. */
function agentMeta(agent: AccountAgent) {
  const provider = builtInAgents().find((a) => a.executable === agent)?.provider;
  return {
    title: agentTitle(agent),
    empty: provider
      ? `No accounts yet. Sign one in with ${provider} once, and its projects' containers share the login.`
      : "No accounts yet. Sign in once per account.",
    signIn: provider ? `Sign in with ${provider}` : "Sign in",
  };
}

/** An account's email, or its place in its agent's list until it's signed in. */
export const accountName = (accounts: AgentAccount[], account: AgentAccount) =>
  account.email ?? `Account ${accounts.filter((a) => a.agent === account.agent).indexOf(account) + 1}`;

/** The accounts of `agent`: projects use the default one unless they pick another. */
export function AccountList({ agent }: { agent: AccountAgent }) {
  const qc = useQueryClient();
  const { data: settings } = useAgentSettings();
  const { data: projects = [] } = useProjects();
  const [signingIn, setSigningIn] = useState<{ account: AgentAccount; isNew: boolean } | null>(null);
  const [error, setError] = useState<string | null>(null);
  const meta = agentMeta(agent);
  const all = settings?.accounts ?? [];
  const accounts = accountsOf(settings, agent);
  const defaultId = settings?.defaultAccounts[agent] ?? null;
  const refresh = () => qc.invalidateQueries({ queryKey: keys.agentSettings });

  async function act(work: () => Promise<unknown>) {
    setError(null);
    try {
      await work();
    } catch (e) {
      setError(errorMessage(e));
    }
    await refresh();
  }

  const remove = (account: AgentAccount) =>
    act(async () => {
      const warning = await api.removeAccount(account.id);
      if (warning) await message(warning, { title: "Account removed", kind: "warning" });
    });

  return (
    <ListCard
      title={
        <>
          Accounts
          <InfoTip>
            Logins of worki's own for agents in containers and sandboxes, and for Claude Code also on this {platform.host} for
            projects that pick one. Projects use the default account unless they pick another in their settings.
          </InfoTip>
        </>
      }
      icon={<UserRound size={13} className="text-muted" />}
      action={
        <Button
          small
          onClick={() => act(async () => setSigningIn({ account: await api.addAccount(agent), isNew: true }))}
        >
          <Plus size={12} />
          Add account
        </Button>
      }
    >
      {accounts.length > 0 ? (
        accounts.map((a) => (
          <div key={a.id} className="flex items-center gap-3 px-3 py-2 max-md:flex-wrap max-md:justify-end">
            <UserRound
              size={14}
              className={clsx("shrink-0", a.signedInAs ? "text-removed" : a.email ? "text-added" : "text-faint")}
            />
            <div className="min-w-0 flex-1 max-md:basis-[85%]">
              <div className="truncate text-[13px]">{accountName(all, a)}</div>
              <AccountDetails account={a} sharing={settings ? loginSharers(settings, projects, a.id).length : 0} />
            </div>
            <DefaultMark
              isDefault={a.id === defaultId}
              onMakeDefault={() => act(() => api.setDefaultAccount(a.id))}
              label="Default"
            />
            <Button onClick={() => setSigningIn({ account: a, isNew: false })} className="shrink-0 whitespace-nowrap">
              {a.email ? "Sign in again" : meta.signIn}
            </Button>
            <IconButton label="Remove account" onClick={() => remove(a)}>
              <Trash2 size={13} />
            </IconButton>
          </div>
        ))
      ) : (
        <p className="px-3 py-3 text-[13px] leading-relaxed text-faint">{meta.empty}</p>
      )}
      {error && (
        <div className="px-3 py-2">
          <ErrorText>{error}</ErrorText>
        </div>
      )}
      {signingIn && (
        <SignInDialog
          title={signingIn.account.email ? `Sign in again as ${signingIn.account.email}` : `Sign in to ${meta.title}`}
          flowId={signingIn.account.id}
          starting={`Starting ${meta.title}${platform.signInInContainer ? " in a container" : ""}…`}
          start={(onEvent) => api.logInAccount(signingIn.account.id, onEvent)}
          onClose={async (signedIn) => {
            const { account, isNew } = signingIn;
            setSigningIn(null);
            if (isNew && !signedIn) await api.removeAccount(account.id).catch(() => {});
            refresh();
          }}
        />
      )}
    </ListCard>
  );
}

function AccountDetails({ account, sharing }: { account: AgentAccount; sharing: number }) {
  const lines: ReactNode[] = [];
  if (account.plan || account.organization) {
    lines.push(
      <div key="plan" className="truncate text-[11px] text-faint">
        {[account.plan, account.organization].filter(Boolean).join(" · ")}
      </div>,
    );
  } else if (!account.email) {
    lines.push(
      <div key="status" className="truncate text-[11px] text-faint">
        Not signed in yet
      </div>,
    );
  }
  if (account.signedInAs) {
    lines.push(
      <div key="other" className="text-[11px] text-removed">
        Its login signs in as {account.signedInAs} now. Sign in again as {account.email ?? "this account"}.
      </div>,
    );
  }
  if (account.agent === "claude" && sharing > 1) {
    lines.push(
      <div key="shared" className="mt-0.5">
        <SharedBadge>Login folder shared by {sharing} projects</SharedBadge>
      </div>,
    );
  }
  return <>{lines}</>;
}

/** Picks the account of `agent` the project uses: the default one, another, or (with `none`) none. */
export function AccountSelect({
  projectId,
  agent,
  none,
  noDefault,
  disabled,
  onChange,
}: {
  projectId: string;
  agent: AccountAgent;
  none?: string;
  /** Leaves out the default account: the project uses one only when it picks it. */
  noDefault?: boolean;
  disabled?: boolean;
  onChange: (change: () => Promise<void>) => void;
}) {
  const { data: settings } = useAgentSettings();
  if (!settings) return null;
  const all = settings.accounts;
  const accounts = all.filter((a) => a.agent === agent);
  const chosen = settings.accountChoices[agent] ?? {};
  const value = projectId in chosen ? (chosen[projectId] ?? "none") : noDefault ? "none" : "";
  const fallback = accounts.find((a) => a.id === settings.defaultAccounts[agent]);
  return (
    <Select
      className="h-8 text-[13px]"
      value={value}
      disabled={disabled}
      onChange={(e) => {
        const choice = e.target.value;
        onChange(() => api.setProjectAccount(projectId, agent, choice === "", choice === "none" ? null : choice || null));
      }}
    >
      {!noDefault && <option value="">Default ({fallback ? accountName(all, fallback) : "none"})</option>}
      {accounts.map((a) => (
        <option key={a.id} value={a.id}>
          {accountName(all, a)}
        </option>
      ))}
      {none && <option value="none">{none}</option>}
    </Select>
  );
}

/** Which account of `agent` the project's containers share the login of: for agents whose login
 * worki links into containers. */
export function ProjectAgentAccount({
  projectId,
  agent,
  place,
}: {
  projectId: string;
  agent: AccountAgent;
  place: AccountPlace;
}) {
  const { data: settings } = useAgentSettings();
  const { busy, error, save } = useSaveAgentSettings();
  if (!settings) return null;
  const meta = agentMeta(agent);
  const onMac = place === "mac";
  const usedId = usedAccountOf(settings, agent, projectId, place);
  const used = settings.accounts.find((a) => a.id === usedId);
  const any = accountsOf(settings, agent).length > 0;

  const hint = used
    ? used.email
      ? onMac
        ? `Sessions use the account's login, renewed wherever it's used, and ${meta.title} files of the project's own. They switch over when they next start.`
        : "Containers share the account's login, renewed wherever it's used. A worktree's container switches over at its next session start while no agent runs in it."
      : "The account isn't signed in yet: sign it in under Settings › Agents."
    : onMac
      ? `${meta.title} uses your own login and files on this ${platform.host}.`
      : `${meta.title} signs in inside each container by itself.`;

  return (
    <Group title={meta.title} icon={<AgentIcon command={agent} />} boxed>
      <Field
        label="Account"
        hint={hint}
        note={!any && `Add ${meta.title} accounts under Settings › Agents to share one's login.`}
      >
        <AccountSelect
          projectId={projectId}
          agent={agent}
          none={onMac ? `None: your own login on this ${platform.host}` : "None: sign in inside each container"}
          noDefault={onMac}
          disabled={busy}
          onChange={save}
        />
      </Field>
      <ErrorText>{error}</ErrorText>
    </Group>
  );
}

/** An agent's sign-in, as sign-in `flowId` in the backend: open the
 * link it sends, then paste the code the page shows. */
export function SignInDialog({
  title,
  flowId,
  starting,
  start,
  onClose,
}: {
  title: string;
  flowId: string;
  starting: string;
  start: (onEvent: (event: LoginEvent) => void) => Promise<unknown>;
  onClose: (signedIn: boolean) => void;
}) {
  const [url, setUrl] = useState<string | null>(null);
  const [deviceCode, setDeviceCode] = useState<string | null>(null);
  const [lastLine, setLastLine] = useState<string | null>(null);
  const [code, setCode] = useState("");
  const [sent, setSent] = useState(false);
  const [error, setError] = useState<string | null>(null);
  const started = useRef(false);
  const done = useRef(false);

  // Started once, not undone in a cleanup: React runs effects twice in development, and a
  // second sign-in replaces the first in the backend.
  useEffect(() => {
    if (started.current) return;
    started.current = true;
    start((event) => {
      if (event.kind === "url") setUrl(event.url);
      else if (event.kind === "code") setDeviceCode(event.code);
      else setLastLine(event.line);
    })
      .then(() => {
        done.current = true;
        onClose(true);
      })
      .catch((e) => {
        done.current = true;
        setError(errorMessage(e));
      });
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [flowId]);

  const close = () => {
    if (!done.current) api.cancelLogin(flowId);
    onClose(false);
  };

  const submit = async () => {
    if (!code.trim()) return;
    setError(null);
    try {
      await api.enterLoginCode(flowId, code);
      setSent(true);
    } catch (e) {
      setError(errorMessage(e));
    }
  };

  return (
    <NestedDialog
      title={title}
      onClose={close}
      width={460}
      footer={
        <>
          <Button variant="ghost" onClick={close}>
            Cancel
          </Button>
          {!deviceCode && (
            <Button variant="primary" onClick={submit} disabled={!url || sent || !code.trim()}>
              {sent && !error && <LoaderCircle size={12} className="animate-spin" />}
              Sign in
            </Button>
          )}
        </>
      }
    >
      {!url && !error ? (
        <div className="flex items-center gap-2 text-[13px] text-muted">
          <LoaderCircle size={13} className="animate-spin" />
          {starting}
        </div>
      ) : (
        url && (
          <>
            <div className="flex flex-col gap-1.5">
              <span className="text-xs font-medium text-muted">1. Approve with the account to use</span>
              <Button className="self-start" onClick={() => openUrl(url)}>
                <ExternalLink size={12} />
                Open sign-in page
              </Button>
            </div>
            {deviceCode ? (
              <div className="flex flex-col gap-1.5">
                <span className="text-xs font-medium text-muted">2. Enter this code on the page</span>
                <div className="flex items-center gap-2">
                  <code className="select-all rounded border border-border px-2 py-1 font-mono text-[15px] tracking-wider">
                    {deviceCode}
                  </code>
                  {!error && (
                    <span className="flex items-center gap-1.5 text-[12px] text-faint">
                      <LoaderCircle size={12} className="animate-spin" />
                      Waiting for the approval…
                    </span>
                  )}
                </div>
              </div>
            ) : (
            <form
              onSubmit={(e) => {
                e.preventDefault();
                submit();
              }}
            >
              <Field label="2. Paste the code the page shows">
                <Input
                  autoFocus
                  value={code}
                  disabled={sent && !error}
                  onChange={(e) => setCode(e.target.value)}
                  className="font-mono"
                />
              </Field>
            </form>
            )}
          </>
        )
      )}
      {lastLine && sent && <p className="truncate font-mono text-[11px] text-faint">{lastLine}</p>}
      <ErrorText>{error}</ErrorText>
    </NestedDialog>
  );
}
