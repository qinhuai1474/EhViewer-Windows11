/** Stores compressed bytes only. Each mounted consumer owns its own object URL. */
export class BlobCache<K> {
  private entries = new Map<K, Blob>();
  private bytes = 0;
  private limit: number;
  private budget: number;

  constructor(limit: number, budget: number) {
    this.limit = limit;
    this.budget = budget;
  }

  get(key: K) {
    const blob = this.entries.get(key);
    if (blob) {
      this.entries.delete(key);
      this.entries.set(key, blob);
    }
    return blob;
  }

  delete(key: K) {
    this.bytes -= this.entries.get(key)?.size ?? 0;
    this.entries.delete(key);
  }

  put(key: K, blob: Blob) {
    this.delete(key);
    if (blob.size > this.budget) return;
    this.entries.set(key, blob);
    this.bytes += blob.size;
    while (this.entries.size > this.limit || this.bytes > this.budget) {
      this.delete(this.entries.keys().next().value!);
    }
  }

  retain(keep: (key: K) => boolean) {
    for (const key of this.entries.keys()) if (!keep(key)) this.delete(key);
  }

  clear() {
    this.entries.clear();
    this.bytes = 0;
  }
}

export function inWindow(page: number, current: number, ahead: number) {
  return page >= current - 2 && page <= current + Math.max(2, ahead + 2);
}

// A preview sprite may back many visible tiles. Share one decode until the last tile leaves.
const leases = new WeakMap<Blob, { src: string; count: number }>();

export function acquireImage(blob: Blob) {
  const entry = leases.get(blob) ?? { src: URL.createObjectURL(blob), count: 0 };
  leases.set(blob, entry);
  entry.count++;
  let released = false;
  return {
    src: entry.src,
    release() {
      if (released) return;
      released = true;
      if (--entry.count === 0) {
        leases.delete(blob);
        URL.revokeObjectURL(entry.src);
      }
    },
  };
}
