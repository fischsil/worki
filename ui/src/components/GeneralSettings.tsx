import { LoaderCircle, RefreshCw } from "lucide-react";

import { errorMessage } from "../lib/api";
import { useIsolationSettings, useUpdateIsolationSettings } from "../lib/queries";
import { useKeepAwake } from "../lib/awake";
import { useNarrow } from "../lib/narrow";
import { useInstall } from "../lib/install";
import { usePush } from "../lib/push";
import { useUi } from "../lib/store";
import { checkForUpdates, useUpdates } from "../lib/updates";
import { Button, Checkbox, ErrorText, Group, InfoText, SettingsSection } from "./ui";
import { platform } from "../lib/platform";
import { offers } from "../lib/transport";
import { BrowserAccess } from "./BrowserAccess";
import { InstallButton, installHelp } from "./InstallApp";
import { InstallUpdateButton } from "./UpdateDialog";

export function GeneralSettings() {
  const autoUpdate = useUi((s) => s.autoUpdate);
  const setAutoUpdate = useUi((s) => s.setAutoUpdate);
  const updates = useUpdates();
  const showPullRequests = useUi((s) => s.showPullRequests);
  const setShowPullRequests = useUi((s) => s.setShowPullRequests);
  const onlyRequestedReviews = useUi((s) => s.onlyRequestedReviews);
  const setOnlyRequestedReviews = useUi((s) => s.setOnlyRequestedReviews);
  const reopen = useUi((s) => s.reopenSessions);
  const setReopen = useUi((s) => s.setReopenSessions);
  const narrow = useNarrow();
  const [keepAwake, setKeepAwake] = useKeepAwake();
  const { data: isolation } = useIsolationSettings();
  const updateIsolation = useUpdateIsolationSettings();

  return (
    <SettingsSection title="General">
      <div className="flex flex-col gap-6">
        <Group title="Power">
          <Checkbox
            checked={keepAwake}
            onChange={setKeepAwake}
            hint="While an agent session is open. The display can still turn off; closing the lid still sleeps. The cup icon at the bottom of the sidebar switches it too."
          >
            <span className="text-[13px]">Keep the {platform.host} awake while agents run</span>
          </Checkbox>
        </Group>

        {offers("set_browser_access") && !platform.browserAccessInTray && <BrowserAccess />}

        {!narrow && <InstallApp />}

        {!narrow && <Notifications />}

        <Group title="Updates">
          <Checkbox
            checked={autoUpdate}
            onChange={setAutoUpdate}
            hint="Looks for a new worki release on GitHub when worki starts and every few hours. A new release opens a dialog to update now or skip that version."
          >
            <span className="text-[13px]">Check for updates automatically</span>
          </Checkbox>
          <div className="flex items-center gap-3">
            <Button onClick={() => checkForUpdates()} disabled={updates.status !== "idle"}>
              {updates.status === "checking" ? <LoaderCircle size={12} className="animate-spin" /> : <RefreshCw size={12} />}
              Check now
            </Button>
            {!narrow && <InstallUpdateButton />}
            <span className="text-[13px] text-faint">
              {updates.error
                ? <span className="text-removed">{updates.available ? "The update failed" : "Couldn't check"}: {updates.error}</span>
                : updates.available
                  ? `worki ${updates.available.version} is available.${narrow ? ` Update it on the ${platform.host}.` : ""}`
                  : updates.checkedAt
                    ? "worki is up to date."
                    : null}
            </span>
          </div>
        </Group>

        <Group title={narrow ? "Projects" : "Sidebar"}>
          <Checkbox
            checked={showPullRequests}
            onChange={setShowPullRequests}
            hint="Lists the open pull requests you wrote or review under each project. One without a worktree is greyed out; clicking it creates one. Uses the GitHub CLI (gh)."
          >
            <span className="text-[13px]">Show open pull requests</span>
          </Checkbox>
          {showPullRequests && (
            <Checkbox
              checked={onlyRequestedReviews}
              onChange={setOnlyRequestedReviews}
              hint="Checked: Reviewing lists a pull request only while someone has asked you personally to review it. Unchecked: it also lists pull requests whose review was asked of a team you're in, and the ones you've already reviewed."
            >
              <span className="text-[13px]">Under Reviewing, show only pull requests waiting for my review</span>
            </Checkbox>
          )}
        </Group>

        <Group title="Startup and quit">
          <Checkbox
            checked={reopen}
            onChange={setReopen}
            hint="Agent sessions that were open when worki quit start again and continue their conversations: chats of every agent, and Claude Code, Codex and Grok in a terminal."
          >
            <span className="text-[13px]">Reopen agent sessions on start</span>
          </Checkbox>
          <Checkbox
            checked={isolation?.stopOnQuit ?? false}
            onChange={(stopOnQuit) => updateIsolation.mutate({ stopOnQuit })}
            hint="Off: Docker, Podman, Apple containers and sandboxes keep running, so sessions start faster next time. On: they're stopped to free memory and started again when a session needs them."
          >
            <span className="text-[13px]">Stop containers when worki quits</span>
          </Checkbox>
          <ErrorText>{updateIsolation.error && errorMessage(updateIsolation.error)}</ErrorText>
        </Group>
      </div>
    </SettingsSection>
  );
}

export function InstallApp() {
  const how = useInstall();
  if (!how) return null;
  return (
    <Group title="App">
      <InfoText>Install worki to open it from your home screen, full screen like an app.</InfoText>
      {how === "prompt" ? (
        <div>
          <InstallButton label="Install worki" />
        </div>
      ) : (
        <InfoText>{installHelp[how]}</InfoText>
      )}
    </Group>
  );
}

export function Notifications() {
  const push = usePush();
  const how = useInstall();
  if (!push.supported) {
    if (how !== "ios" && how !== "https") return null;
    return (
      <Group title="Notifications">
        <InfoText>
          {how === "ios"
            ? "iOS sends notifications only to an installed app. Install worki first, then turn them on here."
            : "Notifications need HTTPS, as installing does."}
        </InfoText>
      </Group>
    );
  }
  return (
    <Group title="Notifications">
      <Checkbox
        checked={push.on}
        disabled={push.busy}
        onChange={push.set}
        hint="worki sends them through your browser's push service, also while this page is closed. Tapping one opens the session."
      >
        <span className="text-[13px]">Notify this device when an agent waits for me</span>
      </Checkbox>
      <ErrorText>{push.error}</ErrorText>
    </Group>
  );
}
