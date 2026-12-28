// Ignore focus changes. A visible window behind another window stays active.
export function createActivity(schedule: (fn: () => void) => () => void) {
  let hidden = false;
  let idle = false;
  let cancel: (() => void) | undefined;
  const subscribers = new Set<() => void>();
  const notify = () => subscribers.forEach(fn => fn());

  return {
    subscribe(fn: () => void) {
      subscribers.add(fn);
      return () => { subscribers.delete(fn); };
    },
    hidden: () => hidden,
    idle: () => idle,
    update(next: boolean) {
      if (hidden === next) return;
      hidden = next;
      idle = false;
      cancel?.();
      cancel = undefined;
      if (hidden) {
        cancel = schedule(() => {
          if (!hidden) return;
          idle = true;
          notify();
        });
      }
      notify();
    },
  };
}

export function retainFrame(images: Record<number, string>, current: number, held?: number) {
  const keep: Record<number, string> = {};
  if (images[current]) keep[current] = images[current];
  else if (held !== undefined && images[held]) keep[held] = images[held];
  return keep;
}
