export const OPTIONS = [
  ["仅有种子", 0x10], ["仅已除名画廊", 0x80],
  ["语言", 0x100], ["上传者", 0x200], ["标签", 0x400],
] as const;

export const DEFAULT_FILTERS = {
  category: 0, flags: 0, minRating: 0, pageFrom: "", pageTo: "",
};
export type Filters = typeof DEFAULT_FILTERS;

export function filterError(f: Filters): string {
  if (f.category === 1023) return "请至少选择一个分类";
  const { pageFrom, pageTo } = f;
  if ([pageFrom, pageTo].some(v => v && (!/^\d+$/.test(v) || +v < 1 || +v > 2147483647)))
    return "页数须为正整数";
  if (pageFrom && pageTo && +pageFrom > +pageTo) return "最低页数不能高于最高页数";
  if (+pageFrom > 1000 || (pageTo && +pageTo < 10)) return "站点要求最低页数不超过 1000，最高页数不低于 10";
  if (pageFrom && pageTo && (+pageTo - +pageFrom < 20 || +pageFrom > 0.8 * +pageTo))
    return "范围过窄，页数差至少为 20，最低页数不能超过最高页数的 80%";
  return "";
}

// A cursor can be relative and can omit the search parameters. Keep its
// pagination keys, but use the applied query for the search itself.
export function filteredCursor(base: string, href: string): string {
  const query = new URL(base);
  const target = new URL(href, query);
  if (target.origin !== query.origin) throw new Error("翻页链接与当前站点不一致");
  for (const [key, value] of query.searchParams) {
    if (key === "advsearch" || key.startsWith("f_")) target.searchParams.set(key, value);
  }
  return target.href;
}
