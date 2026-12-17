import type { ProjectIsolation } from "./api";

type Os = "mac" | "linux" | "windows";

const os: Os = /Mac/.test(navigator.userAgent) ? "mac" : /Windows/.test(navigator.userAgent) ? "windows" : "linux";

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
  /** Whether sign-ins run in a throwaway container, because agents keep their login in the OS's credential store. */
  signInInContainer: boolean;
  dictation: boolean;
  appFolder: string;
  appExtension: string;
  /** ⌘ on a Mac. Elsewhere Ctrl, which a focused terminal keeps for its shell. */
  modKey: "meta" | "ctrl";
  /** Browser access lives in the tray menu. Linux keeps it in Settings: some desktops show no tray icon. */
  browserAccessInTray: boolean;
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
    signInInContainer: true,
    dictation: true,
    appFolder: "/Applications",
    appExtension: "app",
    modKey: "meta",
    browserAccessInTray: true,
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
    signInInContainer: false,
    dictation: false,
    appFolder: "/usr/share/applications",
    appExtension: "desktop",
    modKey: "ctrl",
    browserAccessInTray: false,
  },
  windows: {
    host: "PC",
    vault: "Credential Manager",
    revealLabel: "Show in Explorer",
    agentHomes: "",
    terminalTitle: "Local terminal",
    unavailableIsolations: ["macUser", "appleContainer", "dockerSandbox"],
    isolationHints: {
      macUser: "",
      docker: "Each worktree gets its own Docker container. Needs Docker Desktop.",
      podman: "Each worktree gets its own container in the Podman machine VM. Needs Podman.",
    },
    userRemoval: { busy: "Removing…", note: "" },
    signInInContainer: false,
    dictation: false,
    appFolder: "C:\\Program Files",
    appExtension: "exe",
    modKey: "ctrl",
    browserAccessInTray: true,
  },
};

export const platform = PLATFORMS[os];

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
