import { BlobCache } from "./blobCache.ts";

/** One reader instance. Backgrounding cancels work but retains committed images. */
export class ReaderImages {
  readonly compressed = new BlobCache<number>(60, 48 * 1024 * 1024);
  readonly loaded = new Set<number>();
  private pending = new Set<number>();
  private owned = new Set<string>();
  private committed: Record<number, string> = {};
  generation = 0;

  begin(page: number) {
    if (this.pending.has(page) || this.loaded.has(page)) return false;
    this.pending.add(page);
    return true;
  }

  end(page: number, session: number) {
    if (this.generation === session) this.pending.delete(page);
  }

  cancel() {
    this.generation++;
    this.pending.clear();
  }

  reset() {
    this.cancel();
    this.compressed.clear();
    for (const src of this.owned) URL.revokeObjectURL(src);
    this.owned.clear();
    this.loaded.clear();
    this.committed = {};
  }

  async publish(page: number, blob: Blob, prefetch: boolean, wanted: () => boolean,
                show: (src: string) => void) {
    if (!wanted()) return false;
    const session = this.generation;
    this.compressed.put(page, blob);
    if (prefetch && this.compressed.get(page)) return true;
    const src = URL.createObjectURL(blob);
    try {
      const probe = new Image();
      probe.src = src;
      await probe.decode();
    } catch {
      URL.revokeObjectURL(src);
      if (session === this.generation) this.compressed.delete(page);
      return false;
    }
    if (session !== this.generation || !wanted()) {
      URL.revokeObjectURL(src);
      return false;
    }
    this.owned.add(src);
    this.loaded.add(page);
    show(src);
    return true;
  }

  // A queued React update may still own a URL absent from the current frame.
  commit(images: Record<number, string>) {
    for (const [key, src] of Object.entries(this.committed)) {
      const page = Number(key);
      if (images[page] !== src && this.owned.delete(src)) URL.revokeObjectURL(src);
      if (!(page in images)) this.loaded.delete(page);
    }
    this.committed = images;
  }
}
