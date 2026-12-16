import { api, type FileOptions } from "./api";
import { isDesktop } from "./transport";

/** Native dialogs and the system's apps in the desktop app; the browser's own in a browser. */
export const ask = (text: string, options: Parameters<typeof api.askDialog>[1]) =>
  isDesktop() ? api.askDialog(text, options) : Promise.resolve(window.confirm(text));

export const message = (text: string, options: Parameters<typeof api.showMessage>[1]) =>
  isDesktop() ? api.showMessage(text, options) : Promise.resolve(window.alert(text));

export const openUrl = (url: string) =>
  isDesktop() ? api.openUrl(url) : Promise.resolve(void window.open(url, "_blank", "noopener"));

export const revealItemInDir = (path: string) => (isDesktop() ? api.revealPath(path) : Promise.resolve());

/** One path for a folder or a file, several with `multiple`, null when the user cancelled. In a
 * browser, a folder is a path typed on the server, and files can't be picked. */
export async function open(options: FileOptions & { multiple: true }): Promise<string[] | null>;
export async function open(options: FileOptions & { multiple?: false }): Promise<string | null>;
export async function open(options: FileOptions): Promise<string | string[] | null> {
  if (!isDesktop()) return options.directory ? window.prompt(`${options.title ?? "Folder"} (a path on the server)`) : null;
  const paths = await api.openDialog(options);
  if (options.multiple) return paths.length ? paths : null;
  return paths[0] ?? null;
}

export const save = (options: FileOptions) => (isDesktop() ? api.saveDialog(options) : Promise.resolve(null));
