import { Skeleton } from "../components/Skeleton";
import { byName } from "../lib/nameOrder";
import { DEFAULT_FILTERS, filterError, filteredCursor, OPTIONS, type Filters } from "../lib/galleryFilters";
import { useSitePreferences } from "../lib/Site";
import { browserKey } from "../lib/session";
import { useEffect, useRef, useState } from "react";
import type { GalleryItem, GalleryListResult } from "../types";
import { AS_SNAME, AS_STAGS, MODE_NORMAL, MODE_WHATS_HOT } from "../types";
import { watchDownloads } from "../lib/watchDownloads";
import { buildListUrl, queuedGalleryIds, getGalleryList, onDownloadChanged } from "../lib/api";
import { GalleryGrid } from "./GalleryGrid";
import { Pagination } from "./Pagination";
import "./browser.css";

const CATEGORIES = [
  { label: "Misc", bit: 0x1 },
  { label: "Doujinshi", bit: 0x2 },
  { label: "Manga", bit: 0x4 },
  { label: "Artist CG", bit: 0x8 },
  { label: "Game CG", bit: 0x10 },
  { label: "Image Set", bit: 0x20 },
  { label: "Cosplay", bit: 0x40 },
  { label: "Asian Porn", bit: 0x80 },
  { label: "Non-H", bit: 0x100 },
  { label: "Western", bit: 0x200 },
] as const;

const HISTORY_KEY = "ehviewer.search.history";
const HISTORY_MAX = 20;
const ORDER_KEY = HISTORY_KEY + ".order";
type HistoryOrder = "time" | "name";

function loadOrder(): HistoryOrder {
  try { return localStorage.getItem(ORDER_KEY) === "name" ? "name" : "time"; }
  catch { return "time"; }
}

interface Props {
  showSearch: boolean;
  onOpen?: (item: GalleryItem) => void;
}

// The gallery view replaces this page while a gallery is open, unmounting the
// browser. Keep the last search/browse state per mode so returning from a
// detail page (or switching sections) restores the original interface instead
// of clearing the search bar and reloading from page 0.
interface SavedState {
  keyword: string;
  resultKeyword: string;
  filters: Filters;
  base: string;
  page: number;
  data: (GalleryListResult & { japanese: boolean; href?: string }) | null;
  scrollTop: number;
}
const SAVED: Partial<Record<string, SavedState>> = {};

function loadHistory(): string[] {
  try {
    const raw = localStorage.getItem(HISTORY_KEY);
    if (!raw) return [];
    const arr: unknown = JSON.parse(raw);
    return Array.isArray(arr)
      ? arr.filter((x): x is string => typeof x === "string" && x.trim() !== "")
      : [];
  } catch {
    return [];
  }
}

function saveHistory(history: string[]) {
  try {
    localStorage.setItem(HISTORY_KEY, JSON.stringify(history));
  } catch {
    /* storage unavailable or full — ignore */
  }
}

function setContentY(y: number) {
  const el = document.querySelector<HTMLElement>(".content");
  if (el) el.scrollTop = y;
}

export function GalleryBrowser({ showSearch, onOpen }: Props) {
  const { site, showJpn } = useSitePreferences();
  const cacheKey = browserKey(site, showSearch);
  const saved = SAVED[cacheKey];
  const request = useRef(0);
  const typing = useRef<ReturnType<typeof setTimeout> | undefined>(undefined);
  const base = useRef(saved?.base ?? "");
  const retry = useRef<() => void>(() => {});
  // Latest `.content` scrollTop, tracked live so it survives unmount even
  // though React has already swapped the detail view in by cleanup time.
  const scrollRef = useRef(0);

  const [resultKeyword, setResultKeyword] = useState(saved?.resultKeyword ?? "");
  const [keyword, setKeyword] = useState(saved?.keyword ?? "");
  const [filters, setFilters] = useState(saved?.filters ?? DEFAULT_FILTERS);
  const [draft, setDraft] = useState(filters);
  const problem = filterError(draft);
  const pending = (Object.keys(draft) as (keyof Filters)[]).some(k => draft[k] !== filters[k]);
  const change = (patch: Partial<Filters>) => {
    clearTimeout(typing.current);
    setDraft(prev => ({ ...prev, ...patch }));
  };
  const [page, setPage] = useState(saved?.page ?? 0);
  const [data, setData] = useState<SavedState["data"]>(saved?.data ?? null);
  const [loading, setLoading] = useState(!saved?.data);
  const [error, setError] = useState<string | null>(null);

  const [history, setHistory] = useState<string[]>(loadHistory);
  const [order, setOrder] = useState<HistoryOrder>(loadOrder);
  const changeOrder = (next: HistoryOrder) => {
    setOrder(next);
    try { localStorage.setItem(ORDER_KEY, next); } catch { /* session only */ }
  };
  const [historyOpen, setHistoryOpen] = useState(false);

  // Gallery gids that are already in the download queue (authoritative source
  // so the quick-download icon stays visible once a gallery is queued).
  const [downloaded, setDownloaded] = useState<Set<number>>(new Set());

  const load = async (targetPage: number, kw = resultKeyword, active = filters, href?: string) => {
    clearTimeout(typing.current);
    const id = ++request.current;
    retry.current = () => void load(targetPage, kw, active, href);
    setLoading(true);
    setError(null);
    try {
      const url = href ? filteredCursor(base.current, href) : await buildListUrl({
        mode: showSearch ? MODE_NORMAL : MODE_WHATS_HOT,
        site, keyword: kw.trim() || null, category: active.category, page: targetPage,
        advance: AS_SNAME | AS_STAGS | active.flags, minRating: active.minRating,
        pageFrom: Number(active.pageFrom) || -1, pageTo: Number(active.pageTo) || -1,
      });
      if (id !== request.current) return;
      const result = await getGalleryList(url);
      if (!showSearch) {
        const baseUrl = new URL(url);
        const seen = new Set([baseUrl.href]);
        const items = new Map(result.items.map(item => [item.gid, item]));
        let next = result.nav.next;
        while (next && id === request.current) {
          const link = new URL(next, baseUrl);
          if (link.origin !== baseUrl.origin || link.pathname !== baseUrl.pathname || seen.has(link.href)) break;
          seen.add(link.href);
          const more = await getGalleryList(link.href);
          const before = items.size;
          for (const item of more.items) items.set(item.gid, item);
          if (items.size === before) break;
          next = more.nav.next;
        }
        result.items = [...items.values()];
      }
      if (id !== request.current) return;
      if (!href) base.current = url;
      setFilters(active);
      setResultKeyword(kw.trim());
      setData({ ...result, japanese: showJpn, href });
      setPage(targetPage);
      setContentY(0);
    } catch (e) {
      if (id === request.current) setError(String(e));
    } finally {
      if (id === request.current) setLoading(false);
    }
  };

  useEffect(() => {
    if (!data) void load(0, keyword);
    else if (data.japanese !== showJpn) void load(page, resultKeyword, filters, data.href);
    return () => {
      clearTimeout(typing.current);
      request.current++;
    };
  }, [cacheKey, showJpn]);

  // Track the live scroll position of the list so it can be restored on return.
  useEffect(() => {
    const el = document.querySelector<HTMLElement>(".content");
    if (!el) return;
    const onScroll = () => {
      scrollRef.current = el.scrollTop;
    };
    onScroll();
    el.addEventListener("scroll", onScroll, { passive: true });
    return () => el.removeEventListener("scroll", onScroll);
  }, []);

  // Returning from a detail page: put the scroll position back where it was.
  useEffect(() => {
    if (!saved) return;
    const y = SAVED[cacheKey]?.scrollTop ?? 0;
    if (y > 0) requestAnimationFrame(() => setContentY(y));
    // Run once per mount; grid height is stable (fixed card aspect ratios).
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, []);

  useEffect(() => watchDownloads(onDownloadChanged, queuedGalleryIds,
    ids => setDownloaded(new Set(ids)),
  ), []);

  // Persist the latest browse state (incl. scroll) so it survives unmount.
  useEffect(() => {
    return () => {
      SAVED[cacheKey] = {
        keyword, resultKeyword,
        filters, base: base.current,
        page,
        data,
        scrollTop: scrollRef.current,
      };
    };
  }, [cacheKey, keyword, resultKeyword, filters, page, data]);

  const replaceHistory = (next: string[]) => {
    saveHistory(next);
    setHistory(next);
  };
  const addHistory = (kw: string) => {
    const k = kw.trim();
    if (k) replaceHistory([k, ...history.filter(x => x !== k)].slice(0, HISTORY_MAX));
  };
  const clearHistory = () => replaceHistory([]);
  const removeHistory = (entry: string) => replaceHistory(history.filter(h => h !== entry));

  const applyHistory = (k: string) => {
    setHistoryOpen(false);
    setKeyword(k);
    addHistory(k);
    load(0, k);
  };

  const submitSearch = (e: React.FormEvent) => {
    e.preventDefault();
    if (problem) return;
    addHistory(keyword);
    void load(0, keyword, draft);
  };
  const refreshPopular = () => {
    scrollRef.current = 0;
    setContentY(0);
    void load(0);
  };
  const reset = () => {
    setDraft(DEFAULT_FILTERS);
    void load(0, keyword, DEFAULT_FILTERS);
  };

  return (
    <div className="browser">
      {showSearch ? (
        <form className="search-bar" onSubmit={submitSearch}>
          <div className="search-field">
            <input
              value={keyword}
              onChange={(e) => {
                const value = e.currentTarget.value;
                setKeyword(value);
                clearTimeout(typing.current);
                if (pending || problem) return;
                typing.current = setTimeout(() => void load(0, value), 400);
              }}
              onFocus={() => setHistoryOpen(true)}
              onClick={() => setHistoryOpen(true)}
              onBlur={() => setTimeout(() => setHistoryOpen(false), 150)}
              placeholder="搜索画廊（标题/标签）…"
              className="search-input"
            />
            {historyOpen && history.length > 0 && (
              <div
                className="search-history"
                onMouseDown={(e) => e.preventDefault()}
              >
                <div className="history-head">
                  <span>搜索记录</span>
                  <div className="history-order" role="group" aria-label="搜索记录排序">
                    <button type="button" aria-pressed={order === "time"} onClick={() => changeOrder("time")}>按时间</button>
                    <button type="button" aria-pressed={order === "name"} onClick={() => changeOrder("name")}>按名称</button>
                  </div>
                  <button
                    type="button"
                    className="history-clear"
                    onClick={clearHistory}
                  >
                    清空
                  </button>
                </div>
                <ul>
                  {(order === "name" ? byName(history) : history).map((h) => (
                    <li key={h} className="history-row">
                      <button
                        type="button"
                        className="history-item"
                        onClick={() => applyHistory(h)}
                      >
                        {h}
                      </button>
                      <button
                        type="button"
                        className="history-remove"
                        aria-label={`删除搜索记录 ${h}`}
                        title="删除该记录"
                        onClick={() => removeHistory(h)}
                      >
                        ×
                      </button>
                    </li>
                  ))}
                </ul>
              </div>
            )}
          </div>
          <button type="submit" className="search-go">搜索</button>
          <details className="filter-panel">
            <summary>高级筛选{problem ? " · " + problem : pending ? " · 待应用" :
              filters.category || filters.flags || filters.minRating || filters.pageFrom || filters.pageTo ? " · 已应用" : ""}</summary>
            <div className="filter-row">
              <button type="button" onClick={() => change({ category: 0 })}>全选</button>
              <button type="button" onClick={() => change({ category: draft.category ^ 1023 })}>反选</button>
              {CATEGORIES.map((c) => (
                <label key={c.bit} className="filter-check">
                  <input
                    type="checkbox"
                    checked={!(draft.category & c.bit)}
                    onChange={() => change({ category: draft.category ^ c.bit })}
                  />
                  {c.label}
                </label>
              ))}
            </div>
            <div className="filter-row">
              <label>最低评分
                <select
                  value={draft.minRating}
                  onChange={e => change({ minRating: Number(e.target.value) })}
                >
                  <option value={0}>不限</option>
                  {[2, 3, 4, 5].map((r) => <option key={r} value={r}>{r}.0</option>)}
                </select>
              </label>
              <span>页数
                <input inputMode="numeric" aria-label="最低页数" value={draft.pageFrom} onChange={e => change({ pageFrom: e.target.value })} placeholder="≥" className="num" />
                —
                <input inputMode="numeric" aria-label="最高页数" value={draft.pageTo} onChange={e => change({ pageTo: e.target.value })} placeholder="≤" className="num" />
              </span>
            </div>
            <div className="filter-row">
              {OPTIONS.slice(0, 2).map(([label, bit]) => (
                <label key={bit} className="filter-check">
                  <input type="checkbox" checked={!!(draft.flags & bit)}
                    onChange={() => change({ flags: draft.flags ^ bit })} />
                  {label}
                </label>
              ))}
            </div>
            <div className="filter-row">
              <span>不使用网站默认筛选</span>
              {OPTIONS.slice(2).map(([label, bit]) => (
                <label key={bit} className="filter-check">
                  <input type="checkbox" checked={!!(draft.flags & bit)}
                    onChange={() => change({ flags: draft.flags ^ bit })} />
                  {label}
                </label>
              ))}
            </div>
            <div className="filter-row">
              <button type="submit" disabled={!!problem}>应用</button>
              <button type="button" onClick={reset}>重置筛选</button>
              {!!draft.flags && !keyword.trim() && <span>输入关键词后，部分筛选才会生效</span>}
            </div>
          </details>
        </form>
      ) : (
        <div className="page-title">热门画廊</div>
      )}

      {error ? (
        <div className="state">
          <p>{error}</p>
          <button onClick={() => retry.current()}>重试</button>
        </div>
      ) : loading ? (
        <Skeleton view="gallery" count={data?.items.length || 20} />
      ) : !data?.items?.length ? (
        <div className="state">没有结果</div>
      ) : (
        <>
          <GalleryGrid items={data.items} onOpen={(it) => onOpen?.(it)} downloadedGids={downloaded} />
          {showSearch && <Pagination nav={data.nav} page={page} onPage={p => void load(p)} onHref={(href, p) => void load(p, resultKeyword, filters, href)} />}
        </>
      )}
      {!showSearch && (
        <button
          type="button"
          className="browser-refresh"
          onClick={refreshPopular}
          disabled={loading}
          aria-label="刷新热门画廊"
          title="刷新热门画廊"
        >
          <span aria-hidden="true">↻</span>
          刷新
        </button>
      )}
    </div>
  );
}
