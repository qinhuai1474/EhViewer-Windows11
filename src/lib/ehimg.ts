import { Channel, invoke } from "@tauri-apps/api/core";

import { isBackground } from "./background";
import { BlobCache } from "./blobCache";

const thumbnails = new BlobCache<string>(40, 12 * 1024 * 1024);
const pending = new Map<string, Promise<Blob>>();

export function releaseThumbnails() { thumbnails.clear(); }

interface ProgressPacket {
  received: number;
  total: number;
}

function errMessage(e: unknown): string {
  if (typeof e === "string" && e.trim()) return e;
  if (e instanceof Error && e.message) return e.message;
  return "图片加载失败";
}

// Reader pages have a separate, gallery-scoped cache owned by ReaderPage.
export function remoteImage(url: string, onProgress?: (percent: number) => void): Promise<Blob> {
  const cached = thumbnails.get(url);
  if (cached) {
    onProgress?.(1);
    return Promise.resolve(cached);
  }
  const active = pending.get(url);
  if (active) return active;
  const req = onProgress ? invokeWithProgress(url, onProgress) : invoke<ArrayBuffer>("fetch_image", { url });
  const result = req.then(bytes => {
    const blob = new Blob([bytes]);
    if (!onProgress && !isBackground()) thumbnails.put(url, blob);
    return blob;
  }).catch(e => { throw new Error(errMessage(e)); })
    .finally(() => pending.delete(url));
  pending.set(url, result);
  return result;
}

/** Streams image download progress over a Tauri channel into `onProgress`. */
function invokeWithProgress(
  url: string,
  onProgress: (percent: number) => void,
): Promise<ArrayBuffer> {
  const channel = new Channel<ProgressPacket>();
  channel.onmessage = (packet) => {
    if (packet.total > 0) {
      onProgress(Math.min(1, packet.received / packet.total));
    }
  };
  return invoke<ArrayBuffer>("fetch_image_progress", { url, onEvent: channel });
}
