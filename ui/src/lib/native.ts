import { api, type FileOptions } from "./api";

export const ask = api.askDialog;
export const message = api.showMessage;
export const openUrl = api.openUrl;
export const revealItemInDir = api.revealPath;

/** One path for a folder or a file, several with `multiple`, null when the user cancelled. */
export async function open(options: FileOptions & { multiple: true }): Promise<string[] | null>;
export async function open(options: FileOptions & { multiple?: false }): Promise<string | null>;
export async function open(options: FileOptions): Promise<string | string[] | null> {
  const paths = await api.openDialog(options);
  if (options.multiple) return paths.length ? paths : null;
  return paths[0] ?? null;
}

export const save = api.saveDialog;
