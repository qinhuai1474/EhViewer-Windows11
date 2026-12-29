// Coalesce bursts of queue events without overlapping list requests.
export function watchDownloads<T>(
  subscribe: (refresh: () => void) => Promise<() => void>,
  load: () => Promise<T>,
  update: (data: T) => void,
  fail?: (error: unknown) => void,
) {
  let active = true;
  let loading = false;
  let pending = false;
  async function refresh() {
    if (!active) return;
    if (loading) { pending = true; return; }
    loading = true;
    do {
      pending = false;
      try {
        const data = await load();
        if (active) update(data);
      } catch (error) {
        if (active) fail?.(error);
      }
    } while (active && pending);
    loading = false;
  }
  const off = subscribe(refresh).catch(() => undefined);
  void refresh();
  return () => {
    active = false;
    void off.then(stop => stop?.());
  };
}
