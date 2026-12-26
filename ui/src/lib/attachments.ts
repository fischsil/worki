import { useEffect, useState } from "react";

import { errorMessage } from "./api";
import type { ChatAttachment } from "./sessionTypes";

export interface Pending {
  id: number;
  name: string;
  attachment: ChatAttachment;
}

const AGENT_IMAGE_TYPES = ["image/png", "image/jpeg", "image/gif", "image/webp"];
const MAX_IMAGE = 5 * 1024 * 1024;
const MAX_TEXT = 512 * 1024;
/** Larger images are shrunk: a phone's photos are slow to upload, and the models scale them down anyway. */
const SHRINK_OVER = 1024 * 1024;
const SHRUNK_EDGE = 2048;

let nextPending = 0;

function dataUrl(file: Blob): Promise<string> {
  return new Promise((resolve, reject) => {
    const reader = new FileReader();
    reader.onerror = () => reject(reader.error);
    reader.onload = () => resolve(String(reader.result));
    reader.readAsDataURL(file);
  });
}

async function shrunk(file: File): Promise<Blob> {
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
    const blob = await new Promise<Blob | null>((done) => canvas.toBlob(done, "image/jpeg", 0.85));
    if (!blob) throw new Error("no image");
    return blob;
  } catch {
    throw new Error(`${file.name || "The image"} can't be read as an image here`);
  } finally {
    URL.revokeObjectURL(url);
  }
}

async function readImage(file: File): Promise<Pending> {
  const asIs = AGENT_IMAGE_TYPES.includes(file.type) && (file.size <= SHRINK_OVER || file.type === "image/gif");
  const image = asIs ? file : await shrunk(file);
  const name = file.name || "Pasted image";
  if (image.size > MAX_IMAGE) throw new Error(`${name} is too large to attach (images can be up to 5 MB)`);
  const url = await dataUrl(image);
  return {
    id: nextPending++,
    name,
    attachment: { kind: "image", name, mediaType: image.type, data: url.slice(url.indexOf(",") + 1) },
  };
}

async function readText(file: File): Promise<Pending> {
  if (file.size > MAX_TEXT) throw new Error(`${file.name} is too large to attach (over 512 KB)`);
  try {
    const text = new TextDecoder("utf-8", { fatal: true }).decode(await file.arrayBuffer());
    return { id: nextPending++, name: file.name, attachment: { kind: "text", name: file.name, text } };
  } catch {
    throw new Error(`${file.name} isn't a text file or an image`);
  }
}

/** An image's data URL, for its thumbnail. */
export const preview = (a: Extract<ChatAttachment, { kind: "image" }>) => `data:${a.mediaType};base64,${a.data}`;

const storageKey = (sessionId: string) => `worki-attached:${sessionId}`;

function stored(sessionId: string): Pending[] {
  const saved = JSON.parse(sessionStorage.getItem(storageKey(sessionId)) ?? "[]") as Pending[];
  return saved.map((a) => ({ ...a, id: nextPending++ }));
}

/** The composer's unsent attachments. They survive a reload, which a phone gets when its camera
 * was open long enough to drop the socket. */
export function useAttachments(sessionId: string, onError: (e: string | null) => void) {
  const [attached, setAttached] = useState(() => stored(sessionId));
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
      try {
        const read = await (file.type.startsWith("image/") ? readImage(file) : readText(file));
        setAttached((a) => [...a, read]);
      } catch (e) {
        onError(errorMessage(e));
      }
    }
  };
  const addPaths = (paths: string[]) =>
    setAttached((a) => [
      ...a,
      ...paths.map((path) => ({
        id: nextPending++,
        name: path.split("/").pop() ?? path,
        attachment: { kind: "file" as const, path },
      })),
    ]);
  const remove = (id: number) => setAttached((a) => a.filter((x) => x.id !== id));
  const clear = () => setAttached([]);
  return { attached, addFiles, addPaths, remove, clear };
}
