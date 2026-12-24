export function galleryUrl(site: number, gid: number, token: string) {
  return `https://${site === 1 ? "exhentai.org" : "e-hentai.org"}/g/${gid}/${token}/`;
}

export function browserKey(site: number, search: boolean) {
  return `${site}:${search ? "search" : "popular"}`;
}

export async function initialPage(
  explicit: number | undefined, first: boolean, pages: number, read: () => Promise<number>,
) {
  const page = explicit ?? (first ? 0 : await read());
  return Number.isInteger(page) && page >= 0 && page < pages ? page : 0;
}

// Serialize writes so fast page turns cannot overwrite a newer page with an older one.
export function progressQueue(save: (gid: number, page: number) => Promise<void>) {
  let tail = Promise.resolve();
  return (gid: number, page: number) => {
    tail = tail.catch(() => undefined).then(() => save(gid, page));
    return tail;
  };
}

// One reader session owns this cache. All pages in a group share one request.
export function previewTokens(fetchGroup: (page: number) => Promise<{ index: number; pageUrl: string }[]>) {
  const groups = new Map<number, Promise<Map<number, string>>>();
  function load(page: number) {
    const cached = groups.get(page);
    if (cached) return cached;
    const task = fetchGroup(page).then(rows => {
      if (!rows.length) throw Error("预览列表为空");
      return new Map(rows.map(row => [row.index, row.pageUrl.match(/\/s\/([0-9a-f]{10})\//i)?.[1] ?? ""]));
    }).catch(error => {
      groups.delete(page);
      throw error;
    });
    groups.set(page, task);
    return task;
  }
  return async (index: number) => {
    const first = await load(0);
    const group = await load(Math.floor(index / first.size));
    return group.get(index) ?? "";
  };
}
