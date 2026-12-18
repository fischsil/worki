import { create } from "zustand";

import { demo } from "./transport";

interface InstallPrompt extends Event {
  prompt(): Promise<void>;
}

const standalone = matchMedia("(display-mode: standalone)");
const ios = /iPhone|iPad|iPod/.test(navigator.userAgent) || (/Mac/.test(navigator.userAgent) && navigator.maxTouchPoints > 1);

const store = create<{ prompt: InstallPrompt | null; installed: boolean }>(() => ({
  prompt: null,
  installed: standalone.matches || (navigator as { standalone?: boolean }).standalone === true,
}));

addEventListener("beforeinstallprompt", (e) => {
  e.preventDefault();
  store.setState({ prompt: e as InstallPrompt });
});
addEventListener("appinstalled", () => store.setState({ prompt: null, installed: true }));
standalone.addEventListener("change", () => store.setState({ installed: standalone.matches }));
document.addEventListener("visibilitychange", () => {
  if (document.visibilityState === "visible" && store.getState().installed && !window.__WORKI_WS__) location.reload();
});

/** How this page installs as an app: `prompt` by worki's own button, `ios` and `menu` by the
 * browser's menu, `https` not until it is served over HTTPS. */
export type Install = "prompt" | "ios" | "menu" | "https";

export function useInstall(): Install | null {
  const { prompt, installed } = store();
  if (window.__WORKI_WS__ || demo() || installed) return null;
  if (prompt) return "prompt";
  if (!isSecureContext) return "https";
  return ios ? "ios" : "menu";
}

export async function install() {
  const { prompt } = store.getState();
  store.setState({ prompt: null });
  await prompt?.prompt();
}
