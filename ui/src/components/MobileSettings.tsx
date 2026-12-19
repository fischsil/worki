import { ChevronRight } from "lucide-react";

import { type SettingsTab, useUi } from "../lib/store";
import { InstallApp, Notifications } from "./GeneralSettings";
import { MobilePage, MobileSection } from "./MobileCards";
import { SETTINGS_PAGES } from "./SettingsView";

/** The phone's Settings tab (ADR 0022): what concerns this phone first, then the pages. "Open in"
 * needs a desktop's editor, so it isn't here. */
export function MobileSettings() {
  return (
    <MobilePage title="Settings" className="gap-3">
      <div className="flex flex-col gap-4 rounded-xl border border-line bg-panel p-3 empty:hidden">
        <Notifications />
        <InstallApp />
      </div>
      <Pages ids={["appearance", "general"]} />
      <MobileSection title="Agents">
        <Pages ids={["agents", "isolation", "snapshots", "sshHosts", "variables"]} />
      </MobileSection>
    </MobilePage>
  );
}

function Pages({ ids }: { ids: SettingsTab[] }) {
  const openDialog = useUi((s) => s.openDialog);
  return (
    <div className="flex flex-col divide-y divide-line rounded-xl border border-line bg-panel">
      {ids.map((id) => {
        const page = SETTINGS_PAGES.find((p) => p.id === id)!;
        return (
          <button
            key={id}
            onClick={() => openDialog({ kind: "settings", tab: id })}
            className="flex min-h-14 items-center gap-3 px-3 py-2 text-left"
          >
            <span className="text-muted">{page.icon}</span>
            <span className="flex min-w-0 flex-1 flex-col gap-0.5">
              <span className="text-[15px]">{page.label}</span>
              <span className="truncate text-[12px] text-faint">{page.about}</span>
            </span>
            <ChevronRight size={16} className="text-faint" />
          </button>
        );
      })}
    </div>
  );
}
