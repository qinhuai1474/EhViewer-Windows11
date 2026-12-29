import type { DownloadItem } from "./types";

export const DEFAULT_LABEL = "默认";

// Count labels and states once, regardless of how many label buttons are shown.
export function summarizeDownloads(items: DownloadItem[]) {
  const counts = new Map<string, number>();
  const stats = { total: items.length, completed: 0, active: 0, waiting: 0, paused: 0, failed: 0 };
  const failures: DownloadItem[] = [];
  let current: DownloadItem | undefined;
  for (const item of items) {
    const label = item.label || DEFAULT_LABEL;
    counts.set(label, (counts.get(label) ?? 0) + 1);
    if (item.state === "failed" || item.failures?.length) failures.push(item);
    switch (item.state) {
      case "finished": stats.completed++; break;
      case "downloading": stats.active++; current ??= item; break;
      case "wait": stats.waiting++; break;
      case "paused": stats.paused++; break;
      case "failed": stats.failed++; break;
    }
  }
  return { counts, labels: [...counts.keys()].sort(), stats, failures, current };
}

export function deselect(previous: Set<number>, ids: number[]) {
  const next = new Set(previous);
  for (const id of ids) next.delete(id);
  return next;
}

export async function finishBatch(ops: Array<() => Promise<unknown>>) {
  const results = await Promise.allSettled(ops.map(fn => Promise.resolve().then(fn)));
  const failure = results.find(result => result.status === "rejected");
  if (failure) throw failure.reason;
}
