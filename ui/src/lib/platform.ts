import type { ProjectIsolation } from "./api";

export type Os = "mac" | "linux";

export const os: Os = /Mac/.test(navigator.userAgent) ? "mac" : "linux";

interface Platform {
  host: string;
  vault: string;
  revealLabel: string;
  agentHomes: string;
  terminalTitle: string;
  /** Isolations this OS can't run; the picker hides them unless one is already chosen. */
  unavailableIsolations: ProjectIsolation["kind"][];
  isolationHints: Record<"macUser" | "docker" | "podman", string>;
  userRemoval: { busy: string; note: string };
  signInStarting: (agent: string) => string;
  dictation: boolean;
  appFolder: string;
  appExtension: string;
  /** ⌘ on a Mac. Elsewhere Ctrl, which a focused terminal keeps for its shell. */
  modKey: "meta" | "ctrl";
}

const PLATFORMS: Record<Os, Platform> = {
  mac: {
    host: "Mac",
    vault: "Keychain",
    revealLabel: "Reveal in Finder",
    agentHomes: "/Users",
    terminalTitle: "Mac terminal",
    unavailableIsolations: [],
    isolationHints: {
      macUser: "Agents run as a separate hidden macOS user that can only reach the worktrees assigned to it.",
      docker: "Each worktree gets its own Docker container. Needs Docker Desktop.",
      podman: "Each worktree gets its own container in the Podman machine VM. Needs Podman.",
    },
    userRemoval: {
      busy: "Waiting for Terminal…",
      note: "macOS only allows deleting accounts from Terminal, so worki opens a Terminal window: enter your password there. worki finishes once the account is gone.",
    },
    signInStarting: (agent) => `Starting ${agent} in a container…`,
    dictation: true,
    appFolder: "/Applications",
    appExtension: "app",
    modKey: "meta",
  },
  linux: {
    host: "computer",
    vault: "keyring",
    revealLabel: "Show in Files",
    agentHomes: "/var/lib/worki-agents",
    terminalTitle: "Local terminal",
    unavailableIsolations: ["appleContainer"],
    isolationHints: {
      macUser:
        "Agents run as a separate system user, in a bubblewrap sandbox that hides your home except the worktrees assigned to it.",
      docker: "Each worktree gets its own Docker container. Needs Docker, best in rootless mode.",
      podman: "Each worktree gets its own Podman container. Needs Podman.",
    },
    userRemoval: { busy: "Removing…", note: "The system asks for an administrator password." },
    signInStarting: (agent) => `Starting ${agent}…`,
    dictation: false,
    appFolder: "/usr/share/applications",
    appExtension: "desktop",
    modKey: "ctrl",
  },
};

export const platform = PLATFORMS[os];

export const HOST = platform.host;

export const VAULT = platform.vault;

export const REVEAL_LABEL = platform.revealLabel;

export const AGENT_HOMES = platform.agentHomes;

/** Whether `e` holds worki's shortcut key. */
export function modKey(e: KeyboardEvent): boolean {
  if (platform.modKey === "meta") return e.metaKey;
  return e.ctrlKey && !e.metaKey && !(e.target instanceof Element && e.target.closest(".xterm"));
}

/** A shortcut label in the platform's notation: "⌘⇧N" on a Mac, "Ctrl+Shift+N" elsewhere. */
export function kbd(label: string): string {
  if (platform.modKey === "meta") return label;
  return label.replace(/⌘/g, "Ctrl+").replace(/⇧/g, "Shift+");
}
