import { Monitor, Moon, Square, Squircle, Sun } from "lucide-react";

import { useNarrow } from "../lib/narrow";
import { FONT_SIZES, type Theme, useUi } from "../lib/store";
import { type Choice, Segmented } from "./Segmented";
import { Group, Select, SettingsSection } from "./ui";

const themes: Choice<Theme>[] = [
  { value: "system", label: "System", icon: <Monitor size={13} /> },
  { value: "light", label: "Light", icon: <Sun size={13} /> },
  { value: "dark", label: "Dark", icon: <Moon size={13} /> },
];

const corners: Choice<boolean>[] = [
  { value: false, label: "Standard", icon: <Square size={13} /> },
  { value: true, label: "Rounded", icon: <Squircle size={13} /> },
];

export function AppearanceSettings() {
  const ui = useUi();
  const narrow = useNarrow();
  return (
    <SettingsSection title="Appearance">
      <div className="flex flex-col gap-6">
        <Group title="Theme">
          <Segmented choices={themes} value={ui.theme} onChange={ui.setTheme} />
        </Group>

        <Group title="Corners">
          <Segmented choices={corners} value={ui.rounded} onChange={ui.setRounded} />
        </Group>

        <Group title="Font sizes">
          <div className="grid w-72 max-md:w-full grid-cols-[1fr_auto] items-center gap-x-4 gap-y-2">
            {!narrow && <FontSizeField label="Sidebar" value={ui.sidebarFontSize} onChange={ui.setSidebarFontSize} />}
            <FontSizeField label="Terminal" value={ui.terminalFontSize} onChange={ui.setTerminalFontSize} />
            <FontSizeField label="Chat" value={ui.chatFontSize} onChange={ui.setChatFontSize} />
            <FontSizeField label="Changes panel" value={ui.panelFontSize} onChange={ui.setPanelFontSize} />
            <FontSizeField label="Diff" value={ui.diffFontSize} onChange={ui.setDiffFontSize} />
          </div>
        </Group>
      </div>
    </SettingsSection>
  );
}

function FontSizeField({ label, value, onChange }: { label: string; value: number; onChange: (size: number) => void }) {
  return (
    <label className="contents">
      <span className="text-[13px]">{label}</span>
      <Select value={value} onChange={(e) => onChange(Number(e.target.value))} className="h-7 w-24 text-[13px]">
        {FONT_SIZES.map((size) => (
          <option key={size} value={size}>
            {size} pt
          </option>
        ))}
      </Select>
    </label>
  );
}
