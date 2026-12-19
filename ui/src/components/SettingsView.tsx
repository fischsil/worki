import { AppWindow, Bot, Box, Camera, KeyRound, Palette, Server, Settings } from "lucide-react";

import { useAgentSettings, useIsolationSettings } from "../lib/queries";
import { type SettingsTab, useUi } from "../lib/store";
import { AgentSettingsDialog } from "./AgentSettingsDialog";
import { AppearanceSettings } from "./AppearanceSettings";
import { GeneralSettings } from "./GeneralSettings";
import { IsolationDialog } from "./IsolationDialog";
import { OpenInSettings } from "./OpenInSettings";
import { RemoteOpenInSettings } from "./RemoteOpenIn";
import { type SettingsPage, SettingsWindow } from "./SettingsWindow";
import { SnapshotSettings } from "./SnapshotSettings";
import { SshHostsSettings } from "./SshHostsSettings";
import { EmbeddedDialog } from "./ui";
import { Dialog } from "./Dialog";
import { VariablesEditor } from "./VariablesEditor";
import { platform } from "../lib/platform";
import { offers } from "../lib/transport";

export const SETTINGS_PAGES: SettingsPage<SettingsTab>[] = [
  { id: "general", label: "General", about: "Power, updates, pull requests, startup", icon: <Settings size={14} /> },
  { id: "appearance", label: "Appearance", about: "Theme, corners, font sizes", icon: <Palette size={14} /> },
  { id: "openIn", label: "Open in", icon: <AppWindow size={14} /> },
  { id: "agents", label: "Agents", about: "Commands, accounts, commit messages", icon: <Bot size={14} /> },
  { id: "isolation", label: "Isolation", about: "Where agents run", icon: <Box size={14} /> },
  { id: "snapshots", label: "Snapshots", about: "Saved environments", icon: <Camera size={14} /> },
  { id: "sshHosts", label: "SSH hosts", about: "Computers for remote projects", icon: <Server size={14} /> },
  { id: "variables", label: "Variables", about: "Variables and secrets for every agent", icon: <KeyRound size={14} /> },
];

/** All settings in one window. Changes are saved as they're made. */
export function SettingsView({ tab }: { tab: SettingsTab }) {
  const openDialog = useUi((s) => s.openDialog);
  const closeDialog = useUi((s) => s.closeDialog);
  const { data: agents } = useAgentSettings();
  const { data: isolation } = useIsolationSettings();

  return (
    <SettingsWindow
      label="Settings"
      heading="Settings"
      pages={SETTINGS_PAGES}
      current={tab}
      onSelect={(next) => openDialog({ kind: "settings", tab: next })}
      onClose={closeDialog}
      pageOnly
    >
      <EmbeddedDialog.Provider value>
        <div key={tab} className="flex min-h-0 flex-1 flex-col gap-12 overflow-y-auto px-6 pt-5 pb-8 max-md:px-4">
          {tab === "general" && <GeneralSettings />}
          {tab === "appearance" && <AppearanceSettings />}
          {tab === "openIn" && (offers("open_in_app") ? <OpenInSettings /> : <RemoteOpenInSettings />)}
          {tab === "agents" && agents && <AgentSettingsDialog settings={agents} onClose={closeDialog} />}
          {tab === "isolation" && isolation && <IsolationDialog current={isolation.default} onClose={closeDialog} />}
          {tab === "snapshots" && <SnapshotSettings />}
          {tab === "sshHosts" && <SshHostsSettings />}
          {tab === "variables" && (
            <Dialog
              title="Variables and secrets"
              info={`Every agent gets these as environment variables, wherever it runs. A project's own with the same name wins; projects add theirs in their settings. Secrets are stored in your ${platform.vault}, other variables in worki's settings.`}
              onClose={closeDialog}
            >
              <VariablesEditor scope="global" />
            </Dialog>
          )}
        </div>
      </EmbeddedDialog.Provider>
    </SettingsWindow>
  );
}
