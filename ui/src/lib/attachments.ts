import { useEffect, useState } from "react";

import { api, errorMessage } from "./api";
import type { ChatAttachment } from "./sessionTypes";

export type ImageAttachment = Extract<ChatAttachment, { kind: "image" }>;

export interface Pending {
  id: number;
  name: string;
  attachment: ChatAttachment;
}

const AGENT_IMAGE_TYPES = ["image/png", "image/jpeg", "image/gif", "image/webp"];
const MAX_IMAGE = 5 * 1024 * 1024;
const MAX_TEXT = 512 * 1024;
/** In base64 it must fit one socket frame (16 MB). */
const MAX_FILE = 10 * 1024 * 1024;
/** Larger images are shrunk: a phone's photos are slow to upload, and the models scale them down anyway. */
const SHRINK_OVER = 1024 * 1024;
const SHRUNK_EDGE = 2048;

let nextPending = 0;

const pending = (attachment: ChatAttachment): Pending => ({
  id: nextPending++,
  name: attachment.kind === "file" ? (attachment.path.split("/").pop() ?? attachment.path) : attachment.name,
  attachment,
});

function dataUrl(file: Blob): Promise<string> {
  return new Promise((resolve, reject) => {
    const reader = new FileReader();
    reader.onerror = () => reject(reader.error);
    reader.onload = () => resolve(String(reader.result));
    reader.readAsDataURL(file);
  });
}

async function shrunk(file: File): Promise<Blob | null> {
  const url = URL.createObjectURL(file);
  try {
    const image = new Image();
    image.src = url;
    await image.decode();
    const scale = Math.min(1, SHRUNK_EDGE / Math.max(image.naturalWidth, image.naturalHeight));
    const canvas = document.createElement("canvas");
    canvas.width = Math.round(image.naturalWidth * scale);
    canvas.height = Math.round(image.naturalHeight * scale);
    const ctx = canvas.getContext("2d")!;
    ctx.fillStyle = "#ffffff";
    ctx.fillRect(0, 0, canvas.width, canvas.height);
    ctx.drawImage(image, 0, 0, canvas.width, canvas.height);
    return await new Promise((done) => canvas.toBlob(done, "image/jpeg", 0.85));
  } catch {
    return null;
  } finally {
    URL.revokeObjectURL(url);
  }
}

async function readImage(file: File, name: string): Promise<ChatAttachment | null> {
  const asIs = AGENT_IMAGE_TYPES.includes(file.type) && (file.size <= SHRINK_OVER || file.type === "image/gif");
  const image = asIs ? file : await shrunk(file);
  if (!image || image.size > MAX_IMAGE) return null;
  return { kind: "image", name, mediaType: image.type, data: base64Of(await dataUrl(image)) };
}

async function readText(file: File, name: string): Promise<ChatAttachment | null> {
  if (file.size > MAX_TEXT) return null;
  try {
    const text = new TextDecoder("utf-8", { fatal: true }).decode(await file.arrayBuffer());
    return { kind: "text", name, text };
  } catch {
    return null;
  }
}

/** What can't go into the message is saved where the agent runs. */
async function read(file: File, sessionId: string): Promise<ChatAttachment> {
  const isImage = file.type.startsWith("image/");
  const name = file.name || (isImage ? "Pasted image" : "file");
  const inline = await (isImage ? readImage(file, name) : readText(file, name));
  if (inline) return inline;
  if (file.size > MAX_FILE) throw new Error(`${name} is too large to attach here (files can be up to 10 MB)`);
  const path = await api.saveAttachment(sessionId, name, base64Of(await dataUrl(file)));
  return { kind: "saved", name, path };
}

const base64Of = (url: string) => url.slice(url.indexOf(",") + 1);

/** An image's data URL, for its thumbnail. */
export const preview = (a: ImageAttachment) => `data:${a.mediaType};base64,${a.data}`;

const storageKey = (sessionId: string) => `worki-attached:${sessionId}`;

function stored(sessionId: string): Pending[] {
  const saved = JSON.parse(sessionStorage.getItem(storageKey(sessionId)) ?? "[]") as Pending[];
  return saved.map((a) => ({ ...a, id: nextPending++ }));
}

/** The composer's unsent attachments. They survive a reload, which a phone gets when its camera
 * was open long enough to drop the socket. */
export function useAttachments(sessionId: string, onError: (e: string | null) => void) {
  const [attached, setAttached] = useState(() => stored(sessionId));
  const [adding, setAdding] = useState<string | null>(null);
  useEffect(() => {
    try {
      sessionStorage.removeItem(storageKey(sessionId));
      if (attached.length) sessionStorage.setItem(storageKey(sessionId), JSON.stringify(attached));
    } catch {
      // Over the browser's quota: they stay attached, but not through a reload.
    }
  }, [sessionId, attached]);

  const addFiles = async (files: File[]) => {
    onError(null);
    // One at a time: a phone runs out of memory decoding many photos at once.
    for (const file of files) {
      setAdding(file.name || "Image");
      try {
        const attachment = await read(file, sessionId);
        setAttached((a) => [...a, pending(attachment)]);
      } catch (e) {
        onError(errorMessage(e));
      }
    }
    setAdding(null);
  };
  const addPaths = (paths: string[]) =>
    setAttached((a) => [
      ...a,
      ...paths.map((path) => pending({ kind: "file", path })),
    ]);
  const remove = (id: number) => setAttached((a) => a.filter((x) => x.id !== id));
  const clear = () => setAttached([]);
  return { attached, adding, addFiles, addPaths, remove, clear };
}
