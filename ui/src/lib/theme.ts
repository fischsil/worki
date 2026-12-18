import { useEffect, useSyncExternalStore } from "react";

import { api } from "./api";
import { useUi } from "./store";

const darkQuery = window.matchMedia("(prefers-color-scheme: dark)");

/** Applies the chosen theme to the page and the window (title bar, vibrancy, system controls,
 * a phone's system bars), the chosen font sizes and corners. */
export function useApplyTheme() {
  const theme = useUi((s) => s.theme);
  const rounded = useUi((s) => s.rounded);
  const panelFont = useUi((s) => s.panelFontSize);
  const diffFont = useUi((s) => s.diffFontSize);
  const chatFont = useUi((s) => s.chatFontSize);
  const sidebarFont = useUi((s) => s.sidebarFontSize);
  const dark = useIsDark();
  useEffect(() => {
    const style = document.documentElement.style;
    style.setProperty("--panel-font", `${panelFont}px`);
    style.setProperty("--diff-font", `${diffFont}px`);
    style.setProperty("--chat-font", `${chatFont}px`);
    style.setProperty("--sidebar-font", `${sidebarFont}px`);
  }, [panelFont, diffFont, chatFont, sidebarFont]);
  useEffect(() => {
    document.documentElement.toggleAttribute("data-rounded", rounded);
  }, [rounded]);
  useEffect(() => {
    const root = document.documentElement;
    if (theme === "system") delete root.dataset.theme;
    else root.dataset.theme = theme;
    api.setWindowTheme(theme === "system" ? null : theme).catch(() => {});
  }, [theme]);
  useEffect(() => {
    const color = getComputedStyle(document.documentElement).getPropertyValue("--bar");
    for (const meta of document.querySelectorAll<HTMLMetaElement>('meta[name="theme-color"]')) meta.content = color;
  }, [dark]);
}

const systemDark = () => darkQuery.matches;
const onSystemChange = (notify: () => void) => {
  darkQuery.addEventListener("change", notify);
  return () => darkQuery.removeEventListener("change", notify);
};

export function useIsDark(): boolean {
  const theme = useUi((s) => s.theme);
  const system = useSyncExternalStore(onSystemChange, systemDark);
  return theme === "dark" || (theme === "system" && system);
}
