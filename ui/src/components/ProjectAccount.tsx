import { useQuery, useQueryClient } from "@tanstack/react-query";
import { canReveal, revealItemInDir } from "../lib/native";
import { KeyRound } from "lucide-react";
import { useState } from "react";

import {
  accountsOf,
  builtInAgents,
  type AccountSignIn,
  api,
  errorMessage,
  type AccountPlace,
  type FilesScope,
  type Isolation,
  claudeAccountOf,
  accountPlace,
  loginSharers,
  macSignInOf,
  signInOf,
} from "../lib/api";
import {
  keys,
  useAgentSettings,
  useSaveAgentSettings,
  useProjectEnvironment,
  useProjects,
  useUpdateProjectEnvironment,
} from "../lib/queries";
import { AccountSelect, ProjectAgentAccount, SignInDialog } from "./Accounts";
import { AgentIcon } from "./AgentIcon";
import {
  Button,
  ErrorText,
  Field,
  Group,
  Input,
  Select,
  SharedBadge,
} from "./ui";
import { platform } from "../lib/platform";

/** How the project's agents sign in, with the accounts added under Accounts in the settings. */
export function ProjectAccounts({
  projectId,
  isolation,
}: {
  projectId: string;
  isolation: Isolation;
}) {
  const place = accountPlace(isolation);
  if (!place) {
    return (
      <p className="text-[13px] leading-relaxed text-faint">
        Agents in this project sign in the way its isolation does: accounts are
        for containers, sandboxes and sessions that run as you on this{" "}
        {platform.host}.
      </p>
    );
  }
  return (
    <>
      <ProjectAccount projectId={projectId} place={place} />
      {builtInAgents()
        .filter(
          ({ executable, hasAccounts }) =>
            executable !== "claude" && hasAccounts,
        )
        .map(({ executable: agent }) => (
          <ProjectAgentAccount
            key={agent}
            projectId={projectId}
            agent={agent}
            place={place}
          />
        ))}
      <AgentFilesScope projectId={projectId} place={place} />
    </>
  );
}

/** How the project's Claude Code sessions sign in: with one of the accounts, or by themselves. */
function ProjectAccount({
  projectId,
  place,
}: {
  projectId: string;
  place: AccountPlace;
}) {
  const { data: settings } = useAgentSettings();
  const { busy, error, save } = useSaveAgentSettings();
  const accounts = accountsOf(settings, "claude");
  const onMac = place === "mac";
  const signIn: AccountSignIn = !settings
    ? "session"
    : onMac
      ? macSignInOf(settings, projectId)
      : signInOf(settings, projectId);
  const accountId = settings ? claudeAccountOf(settings, projectId) : null;
  const { data: projects = [] } = useProjects();
  const others = settings
    ? loginSharers(settings, projects, accountId).filter(
        (p) => p.id !== projectId,
      )
    : [];

  const hints: Record<AccountSignIn, string> = {
    folder:
      "Sessions use the account's login, which renews itself. Projects on this account share the login and nothing else: each keeps its own Claude Code folder. Since a sign-in would switch them all, /login and /logout are off in these sessions; sign in again under Settings › Agents.",
    token:
      "Sessions sign in with the account's token, which the account's other token projects use too, and share no files with them.",
    session: onMac
      ? `Sessions use the login Claude Code has on this ${platform.host}, as when you run claude in a terminal.`
      : "Each worktree's sessions sign in themselves with /login. The login stays with that worktree, together with its own Claude Code files, and is shared with nothing, not even the project's other worktrees.",
  };

  return (
    <>
      <Group title="Claude Code" icon={<AgentIcon command="claude" />} boxed>
        <Field
          label={
            <>
              Sign in with
              {signIn === "folder" && (
                <SharedBadge>
                  {others.length
                    ? `Login folder shared with ${others.length} other project${others.length === 1 ? "" : "s"}`
                    : "Login folder shared by the account's projects"}
                </SharedBadge>
              )}
            </>
          }
          hint={hints[signIn]}
          note={
            signIn === "token"
              ? "Downside: the token only runs the model, so Remote Control and Claude in Chrome don't work, and it has to be renewed after a year."
              : !accounts.length &&
                "Add accounts under Settings › Agents to sign in with one."
          }
        >
          <Select
            className="h-8 text-[13px]"
            value={signIn}
            disabled={busy}
            onChange={(e) =>
              save(() =>
                api.setProjectSignIn(
                  projectId,
                  e.target.value as AccountSignIn,
                ),
              )
            }
          >
            {onMac ? (
              <option value="session">This {platform.host}'s own login</option>
            ) : (
              <option value="folder" disabled={!accounts.length}>
                An account's login (login folder shared with its other projects)
              </option>
            )}
            <option value="token" disabled={!accounts.length}>
              An account's sign-in token (token shared with its other projects)
            </option>
            {!onMac && (
              <option value="session">
                Sign in inside each worktree (nothing shared)
              </option>
            )}
          </Select>
        </Field>
        {signIn !== "session" && (
          <Field
            label="Account"
            hint={
              onMac
                ? "Sessions switch over when they next start."
                : "A worktree's container switches over at its next session start while no agent runs in it."
            }
          >
            <AccountSelect
              projectId={projectId}
              agent="claude"
              disabled={busy}
              onChange={save}
            />
          </Field>
        )}
        {signIn === "token" && accountId && (
          <AccountToken
            accountId={accountId}
            email={accounts.find((a) => a.id === accountId)?.email ?? null}
          />
        )}
        <ErrorText>{error}</ErrorText>
      </Group>
    </>
  );
}

function AccountToken({
  accountId,
  email,
}: {
  accountId: string;
  email: string | null;
}) {
  const qc = useQueryClient();
  const { data: stored } = useQuery({
    queryKey: keys.accountToken(accountId),
    queryFn: () => api.accountTokenSet(accountId),
  });
  const [value, setValue] = useState("");
  const [getting, setGetting] = useState(false);
  const [error, setError] = useState<string | null>(null);
  const refresh = () =>
    qc.invalidateQueries({ queryKey: keys.accountToken(accountId) });

  async function save(token: string | null) {
    setError(null);
    try {
      await api.setAccountToken(accountId, token);
      setValue("");
    } catch (e) {
      setError(errorMessage(e));
    } finally {
      await refresh();
    }
  }

  return (
    <Field
      label="Account's sign-in token"
      hint={`Every project on ${email ?? "this account"} that signs in with a token uses it. worki keeps it in the ${platform.vault}.`}
    >
      <div className="flex items-center gap-2">
        {stored && (
          <span className="flex-1 text-[13px] text-muted">Stored.</span>
        )}
        <Button
          variant={stored ? "secondary" : "primary"}
          onClick={() => setGetting(true)}
        >
          <KeyRound size={12} />
          {stored ? "Get a new token" : "Get a token"}
        </Button>
        {stored && (
          <Button variant="ghost" onClick={() => save(null)}>
            Remove
          </Button>
        )}
      </div>
      {!stored && (
        <div className="mt-2 flex gap-2">
          <Input
            type="password"
            className="h-8"
            value={value}
            placeholder="Or paste one from claude setup-token"
            onChange={(e) => setValue(e.target.value)}
          />
          <Button disabled={!value.trim()} onClick={() => save(value)}>
            Save
          </Button>
        </div>
      )}
      <ErrorText>{error}</ErrorText>
      {getting && (
        <SignInDialog
          title={`Get a sign-in token${email ? ` for ${email}` : ""}`}
          flowId={`token:${accountId}`}
          starting="Starting Claude Code in a container…"
          start={(onEvent) => api.obtainAccountToken(accountId, onEvent)}
          onClose={() => {
            setGetting(false);
            refresh();
          }}
        />
      )}
    </Field>
  );
}

/** Where the project's agents keep their files in containers and sandboxes. */
function AgentFilesScope({
  projectId,
  place,
}: {
  projectId: string;
  place: AccountPlace;
}) {
  const { data: environment } = useProjectEnvironment(projectId);
  const update = useUpdateProjectEnvironment(projectId);
  if (!environment) return null;
  const shared = environment.claudeFiles === "project";

  return (
    <Group title="Agent files" boxed>
      <Field
        label={
          <>
            Settings, history and memory of each agent
            {shared && (
              <SharedBadge>Shared by all worktrees in this project</SharedBadge>
            )}
          </>
        }
        hint={
          <>
            {shared
              ? "All the project's worktrees use the same, "
              : place === "mac"
                ? "Each worktree gets its own, "
                : "Each worktree gets its own (Claude Code's starts as a copy of the project's), "}
            {canReveal() ? (
              <button
                type="button"
                className="text-accent hover:underline"
                onClick={() =>
                  api.projectAgentDir(projectId, "claude").then(revealItemInDir)
                }
              >
                kept by worki
              </button>
            ) : (
              "kept by worki"
            )}
            . No other project sees them. They link to the login of the account
            the project uses;{" "}
            {place === "mac"
              ? `on this ${platform.host} that's for Codex, Antigravity and Grok with an account, which start from your own settings. Without one, they use your own files and login.`
              : "an agent without one keeps its files and login to each worktree."}
          </>
        }
      >
        <Select
          className="h-8 text-[13px]"
          value={environment.claudeFiles}
          onChange={(e) =>
            update.mutate({ claudeFiles: e.target.value as FilesScope })
          }
        >
          <option value="project">
            Shared by all worktrees in this project
          </option>
          <option value="worktree">Separate for each worktree</option>
        </Select>
        <ErrorText>{update.error && errorMessage(update.error)}</ErrorText>
      </Field>
    </Group>
  );
}
