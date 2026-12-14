export const hostIsMac = /Mac/.test(navigator.userAgent);

export const REVEAL_LABEL = hostIsMac ? "Reveal in Finder" : "Show in Files";

export const HOST = hostIsMac ? "Mac" : "computer";

export const VAULT = hostIsMac ? "Keychain" : "keyring";

export const AGENT_HOMES = hostIsMac ? "/Users" : "/var/lib/worki-agents";

/** Whether `e` holds worki's shortcut key: ⌘ on a Mac, Ctrl elsewhere, where a focused terminal
 * keeps Ctrl keys for its shell. */
export function modKey(e: KeyboardEvent): boolean {
  if (hostIsMac) return e.metaKey;
  return e.ctrlKey && !e.metaKey && !(e.target instanceof Element && e.target.closest(".xterm"));
}

/** A shortcut label in the platform's notation: "⌘⇧N" on a Mac, "Ctrl+Shift+N" elsewhere. */
export function kbd(label: string): string {
  return hostIsMac ? label : label.replace(/⌘/g, "Ctrl+").replace(/⇧/g, "Shift+");
}
