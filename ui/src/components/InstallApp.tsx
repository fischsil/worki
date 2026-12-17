import { Download } from "lucide-react";

import { install, useInstall } from "../lib/install";
import { Button } from "./ui";

export const installHelp = {
  ios: "In Safari, tap Share, then Add to Home Screen.",
  menu: "Use your browser's menu: Install app, or Add to Home screen.",
  https: "Browsers install only pages served over HTTPS. Run tailscale serve --bg 7340 and open its https:// address.",
};

export function InstallButton({ label = "Install" }: { label?: string }) {
  return (
    <Button onClick={() => void install()}>
      <Download size={14} />
      {label}
    </Button>
  );
}

export function InstallCard() {
  const how = useInstall();
  if (!how) return null;
  return (
    <div className="mt-2 flex items-center gap-3 rounded-xl border border-line bg-panel p-3">
      <div className="flex min-w-0 flex-1 flex-col gap-0.5">
        <span className="text-[15px] font-semibold">Install worki</span>
        <span className="text-[13px] text-muted">
          {how === "prompt" ? "Open it from your home screen, full screen like an app." : installHelp[how]}
        </span>
      </div>
      {how === "prompt" && <InstallButton />}
    </div>
  );
}
