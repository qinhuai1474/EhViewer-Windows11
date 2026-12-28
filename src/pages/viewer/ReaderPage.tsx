import { useBackground, useIdle, isBackground } from "../../lib/background";
import { retainFrame } from "../../lib/activity";
import { useSite } from "../../lib/Site";
import { initialPage, progressQueue, previewTokens } from "../../lib/session";
import { useCallback, useEffect, useLayoutEffect, useMemo, useRef, useState } from "react";
import type { GalleryItem } from "../../types";
import {
  downloadedPage,
  getOnlinePage,
  getPreviewSet,
  getReadingProgress,
  saveReadingProgress,
  settingsGet,
  settingsSet,
} from "../../lib/api";
import { ReaderImages } from "../../lib/readerImages";
import { inWindow } from "../../lib/blobCache";
import { remoteImage } from "../../lib/ehimg";
import "./viewer.css";

type Direction = "ltr" | "rtl" | "vertical";
type Zoom = "original" | "fit_width" | "fit_height" | "fit_screen" | "custom";

interface Props {
  item: GalleryItem;
  startIndex?: number;
  onBack: () => void;
}

const PORTS: Record<Direction, string> = {
  ltr: "LTR",
  rtl: "RTL",
  vertical: "纵式滚动",
};

const STATUS_TEXT: Record<string, string> = {
  loading: "加载中",
  error: "加载失败",
  ok: "",
};

// ----- Phase 2 memory bounds -----
const MAX_PAGER_PAGES = 9; // live object URLs; keep distant pages compressed
const VERT_BEHIND = 30; // vertical pages kept behind the current one (fixed)
const VERT_AHEAD_DEFAULT = 20; // default ahead-prefetch window (vertical + pager)
const VERT_AHEAD_MAX = 20; // user-customisable ceiling for ahead-prefetch
const MAX_RETRY = 3; // automatic per-page load attempts before marking failed
const CLICK_DRAG_THRESHOLD = 8; // px of pointer travel that counts as a drag
const DOUBLE_TAP_MS = 350; // double-click / double-tap window

const ADJ_STORAGE_KEY = (gid: number) => `ehReaderAdj:${gid}`;

function isDirection(v: string): v is Direction {
  return v === "ltr" || v === "rtl" || v === "vertical";
}
function isZoom(v: string): v is Zoom {
  return (
    v === "original" || v === "fit_width" || v === "fit_height" || v === "fit_screen" || v === "custom"
  );
}

/** Reader loading indicator — a determinate progress ring with a percent label
 * while `percent` is known, otherwise an indeterminate spinning circle. Mirrors
 * SXJ's gallery page loader (receivedSize / contentLength when Content-Length is
 * provided, else the generic spinner). */
function LoadingIndicator({
  className,
  percent,
  label = "加载中",
  page,
}: {
  className: string;
  percent?: number;
  label?: string;
  page?: number;
}) {
  const dataProp = page !== undefined ? ({ "data-index": String(page) } as Record<string, string>) : undefined;
  if (percent !== undefined) {
    const pct = Math.round(percent * 100);
    return (
      <div
        {...(dataProp ?? {})}
        className={`${className} reader-loading-det`}
        role="status"
        aria-label={`${label} ${pct}%`}
        style={{ background: `conic-gradient(var(--color-accent) ${pct}%, rgba(91,141,239,0.25) ${pct}%)` }}
      >
        <span>{pct}%</span>
      </div>
    );
  }
  return <div {...(dataProp ?? {})} className={className} role="status" aria-label={label} />;
}

const persistPage = progressQueue(saveReadingProgress);

export function ReaderPage(props: Props) {
  const { item, startIndex } = props;
  const [page, setPage] = useState<number>();
  const [error, setError] = useState(false);
  useEffect(() => {
    let active = true;
    settingsGet().then(s => initialPage(startIndex, s.reading_start_position === "first",
      item.pages, () => getReadingProgress(item.gid)))
      .then(p => { if (active) setPage(p); })
      .catch(() => { if (active) setError(true); });
    return () => { active = false; };
  }, [item.gid, item.pages, startIndex]);
  if (error) return <button onClick={props.onBack}>无法读取进度，返回详情</button>;
  if (page === undefined) return <p>正在读取进度…</p>;
  return <Reader key={item.gid} {...props} startIndex={page} />;
}

function Reader({ item, startIndex, onBack }: Props & { startIndex: number }) {
  const site = useSite();
  const [index, setIndex] = useState(startIndex);
  const [images, setImages] = useState<Record<number, string>>({});
  const [direction, setDirection] = useState<Direction>("ltr");
  const [zoom, setZoom] = useState<Zoom>("fit_width");
  const [scale, setScale] = useState(100);
  const [fullscreen, setFullscreen] = useState(false);
  const [heldPage, setHeldPage] = useState<number>();
  const listRef = useRef<HTMLDivElement>(null);
  const sentinelRef = useRef<HTMLDivElement>(null);
  const drag = useRef<{ x: number; y: number; sl: number; st: number } | null>(null);
  const clickStart = useRef<{ x: number; y: number } | null>(null);
  const scrollRaf = useRef<number | null>(null);
  const restricted = useRef("");
  const noteRestriction = (error: unknown) => {
    const message = error instanceof Error ? error.message : String(error);
    if (message.startsWith("访问受限：")) restricted.current = message;
  };
  const [resources] = useState(() => new ReaderImages());
  const failedRef = useRef<Set<number>>(new Set());
  const isSeekingRef = useRef(false);
  const attemptRef = useRef<Record<number, number>>({});
  const idleTimerRef = useRef<number | null>(null);
  const pagerPrefetchRef = useRef(false);
  const pausedAt = useRef<number | undefined>(undefined);
  const [failed, setFailed] = useState<Set<number>>(new Set());
  const [progress, setProgress] = useState<Record<number, number>>({});
  const [forwardPreload, setForwardPreload] = useState(VERT_AHEAD_DEFAULT);
  const [norm, setNorm] = useState(0); // vertical scroll fraction 0..1 (slider + progress bar)
  const [thumbOpen, setThumbOpen] = useState(false);
  const [barHidden, setBarHidden] = useState(false);
  const [adjMap, setAdjMap] = useState<Record<number, { rot: number; flip: boolean }>>({});

  const verticalRef = useRef(false);
  const indexRef = useRef(index);
  const lastTapRef = useRef(0);
  const turnTimerRef = useRef<number | null>(null);
  const pendingTargetRef = useRef<"prev" | "next" | null>(null);
  verticalRef.current = direction === "vertical";
  indexRef.current = index;

  // Track the WebView native fullscreen state so the toolbar reflects it.
  useEffect(() => {
    const onFs = () => setFullscreen(Boolean(document.fullscreenElement));
    document.addEventListener("fullscreenchange", onFs);
    return () => document.removeEventListener("fullscreenchange", onFs);
  }, []);

  const toggleFs = useCallback(() => {
    if (document.fullscreenElement) {
      document.exitFullscreen().catch(() => undefined);
    } else {
      document.documentElement.requestFullscreen().catch(() => undefined);
    }
  }, []);

  // The parent has already resolved the initial page. Load display preferences here.
  useEffect(() => {
    let alive = true;
    settingsGet()
      .then((s) => {
        if (!alive) return;
        if (isDirection(s.reading_direction)) setDirection(s.reading_direction);
        if (isZoom(s.zoom_mode)) setZoom(s.zoom_mode);
        const pre = typeof s.reading_vertical_preload === "number" ? s.reading_vertical_preload : VERT_AHEAD_DEFAULT;
        setForwardPreload(Math.max(0, Math.min(VERT_AHEAD_MAX, Math.round(pre))));
        try {
          const raw = localStorage.getItem(ADJ_STORAGE_KEY(item.gid));
          if (raw) setAdjMap((JSON.parse(raw) as Record<number, { rot: number; flip: boolean }>) ?? {});
        } catch {
          /* ignore corrupt rotation value */
        }
      })
      .catch(() => undefined);
    return () => { alive = false; };
  }, [site, item.gid]);

  useEffect(() => {
    persistPage(item.gid, index).catch(() => undefined);
  }, [item.gid, index]);

  const tokenFor = useMemo(() => previewTokens(
    page => getPreviewSet(site, item.gid, item.token, page),
  ), [site, item.gid, item.token]);

  const background = useBackground();
  const idle = useIdle();
  const ahead = useRef(forwardPreload);
  ahead.current = forwardPreload;

  useLayoutEffect(() => () => resources.reset(), [resources]);

  useLayoutEffect(() => {
    if (!background) return;
    pausedAt.current = indexRef.current;
    resources.cancel();
    pagerPrefetchRef.current = false;
    setProgress({});
  }, [background, resources]);

  useEffect(() => {
    if (!idle) return;
    resources.compressed.retain(page => Math.abs(page - indexRef.current) <= 2);
    // Vertical rows carry the scroll geometry. Do not replace them with spinners.
    if (!verticalRef.current) setImages(prev => retainFrame(prev, indexRef.current, heldPage));
  }, [idle, resources, heldPage]);

  const loadRange = useCallback(
    async (center: number, mode: "near" | "ahead" | "hover" = "near") => {
      const session = resources.generation;
      const wanted = (i: number) => !isBackground() && resources.generation === session &&
        (mode === "hover" || inWindow(i, indexRef.current, ahead.current));
      const min = Math.max(0, center - 2);
      const max = Math.min(item.pages, center + 3);
      const jobs: number[] = [];
      // Only request pages not yet loaded and not already failed, so this stable
      // callback never re-fetches; failures can be retried explicitly below.
      for (let i = min; i < max; i++) {
        if (!resources.loaded.has(i) && !failedRef.current.has(i)) jobs.push(i);
      }
      if (jobs.length === 0) return;

      jobs.sort((a, b) => Math.abs(a - center) - Math.abs(b - center));
      for (const i of jobs) {
        if (!wanted(i) || failedRef.current.has(i) || !resources.begin(i)) continue;
        try {
          const publish = (blob: Blob) => resources.publish(
            i, blob, mode === "ahead" && Math.abs(indexRef.current - i) > 2,
            () => wanted(i),
            src => {
              failedRef.current.delete(i);
              setImages(prev => ({ ...prev, [i]: src }));
            },
          );
          const local = resources.compressed.get(i) ?? await downloadedPage(item.gid, i).catch(() => null);
          if (local && await publish(local)) continue;
          let done = false;
          // Automatic retry: attempt up to MAX_RETRY times per page; on the final
          // attempt fall back to the original full-res link when it is available.
          for (let attempt = 0; attempt < MAX_RETRY && !done && !restricted.current && wanted(i); attempt++) {
            attemptRef.current[i] = (attemptRef.current[i] ?? 0) + 1;
            let page: { imageUrl: string; originImageUrl?: string | null } | null = null;
            try {
              const token = attempt === 0 ? await tokenFor(i) : "";
              if (restricted.current || !wanted(i)) break;
              page = await getOnlinePage(site, item.gid, item.token, i, token);
            } catch (error) {
              noteRestriction(error);
              page = null;
            }
            const url = page?.imageUrl;
            if (!url || restricted.current || !wanted(i)) continue;
            const target = attempt === MAX_RETRY - 1 && page?.originImageUrl ? page.originImageUrl : url;
            try {
              const src = await remoteImage(target, (p) => {
                if (wanted(i)) setProgress(prev => prev[i] === p ? prev : { ...prev, [i]: p });
              });
              if (session !== resources.generation) break;
              setProgress((prev) => {
                if (!(i in prev)) return prev;
                const next = { ...prev };
                delete next[i];
                return next;
              });
              done = await publish(src);
            } catch (error) {
              noteRestriction(error);
              if (session !== resources.generation) break;
              setProgress((prev) => {
                if (!(i in prev)) return prev;
                const next = { ...prev };
                delete next[i];
                return next;
              });
            }
          }
          if (!done && wanted(i)) {
            failedRef.current.add(i);
            setFailed(new Set(failedRef.current));
          }
        } finally {
          resources.end(i, session);
        }
      }
      // eslint-disable-next-line react-hooks/exhaustive-deps
    },
    [tokenFor, site, item.gid, item.token, item.pages, resources],
  );

  const retry = useCallback(() => {
    resources.reset();
    pagerPrefetchRef.current = false;
    restricted.current = "";
    failedRef.current.clear();
    setFailed(new Set());
    setProgress({});
    attemptRef.current = {};
    setImages({});
    loadRange(index);
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [loadRange, index, resources]);

  const ready = !!images[index];
  // Advance the nearby preload window even when the new page was already cached.
  useEffect(() => {
    if (!background) void loadRange(index);
  }, [index, loadRange, ready, direction, background]);

  // Keep the last decoded frame mounted across short reads. A sustained miss
  // still shows progress, and a failed page always shows its retry action.
  const vertical = direction === "vertical";
  const pageFailed = failed.has(index);
  useEffect(() => {
    if (vertical || pageFailed) setHeldPage(undefined);
    else if (ready) setHeldPage(index);
    else if (heldPage !== undefined) {
      const timer = window.setTimeout(() => setHeldPage(undefined), 200);
      return () => window.clearTimeout(timer);
    }
  }, [index, ready, pageFailed, vertical, heldPage]);

  const scrollToIndex = useCallback((p: number) => {
    const el = listRef.current;
    if (!el) return;
    el.querySelector<HTMLElement>(`[data-index="${p}"]`)?.scrollIntoView({ block: "start" });
  }, []);

  useEffect(() => {
    if (direction === "vertical") scrollToIndex(indexRef.current);
  }, [direction, scrollToIndex]);

  const goto = useCallback(
    (p: number) => {
      const next = Math.max(0, Math.min(item.pages - 1, p));
      setIndex(next);
      if (direction === "vertical") scrollToIndex(next);
    },
    [item.pages, direction, scrollToIndex],
  );

  // Per-page orientation correction (rotate / mirror), persisted to localStorage.
  const rotateCurrent = useCallback((d: 90 | -90 | 180) => {
    setAdjMap((prev) => {
      const c = prev[index] ?? { rot: 0, flip: false };
      return { ...prev, [index]: { rot: (c.rot + d + 360) % 360, flip: c.flip } };
    });
  }, [index]);
  const flipCurrent = useCallback(() => {
    setAdjMap((prev) => {
      const c = prev[index] ?? { rot: 0, flip: false };
      return { ...prev, [index]: { rot: c.rot, flip: !c.flip } };
    });
  }, [index]);

  // Continuous seek: write a scroll fraction (0..1) directly to the viewport.
  const applyNorm = useCallback((k: number) => {
    const el = listRef.current;
    if (!el) return;
    const maxScroll = el.scrollHeight - el.clientHeight;
    if (maxScroll > 0) el.scrollTop = Math.min(maxScroll, Math.max(0, k * maxScroll));
  }, []);

  // Keyboard navigation.
  useEffect(() => {
    const onKey = (e: KeyboardEvent) => {
      // Never intercept while the user is interacting with a form control.
      const t = e.target as HTMLElement | null;
      if (t && (t.tagName === "INPUT" || t.tagName === "SELECT" || t.tagName === "TEXTAREA")) return;
      switch (e.key) {
        case "ArrowRight":
        case "d":
        case "D":
          if (direction === "rtl") goto(index - 1);
          else if (direction !== "vertical") goto(index + 1);
          break;
        case "ArrowLeft":
        case "a":
        case "A":
          if (direction === "rtl") goto(index + 1);
          else if (direction !== "vertical") goto(index - 1);
          break;
        case "ArrowDown":
        case "PageDown":
        case " ":
          if (direction === "vertical") {
            e.preventDefault();
            goto(index + 1);
          }
          break;
        case "ArrowUp":
        case "PageUp":
          if (direction === "vertical") {
            e.preventDefault();
            goto(index - 1);
          }
          break;
        case "[":
          rotateCurrent(-90);
          break;
        case "]":
          rotateCurrent(90);
          break;
        case "0":
          rotateCurrent(180);
          break;
        case "\\":
          flipCurrent();
          break;
        case "t":
        case "T":
          setBarHidden((h) => !h);
          if (idleTimerRef.current != null) clearTimeout(idleTimerRef.current);
          idleTimerRef.current = null;
          break;
        case "f":
        case "F":
          toggleFs();
          break;
      }
    };
    window.addEventListener("keydown", onKey);
    return () => window.removeEventListener("keydown", onKey);
  }, [direction, index, goto, toggleFs, rotateCurrent, flipCurrent]);

  // Vertical scroll: keep current page, progress and prefetch synced to the page
  // nearest the viewport centre (rAF-throttled, pager modes are skipped).
  const onScroll = useCallback(() => {
    if (!verticalRef.current) return;
    if (scrollRaf.current != null) return;
    scrollRaf.current = requestAnimationFrame(() => {
      scrollRaf.current = null;
      const el = listRef.current;
      if (!el) return;
      const mid = el.getBoundingClientRect().top + el.clientHeight / 2;
      let best = -1;
      let bestDist = Number.POSITIVE_INFINITY;
      for (const c of Array.from(el.children)) {
        const i = Number((c as HTMLElement).dataset?.index);
        if (!Number.isFinite(i)) continue;
        const rect = (c as HTMLElement).getBoundingClientRect();
        const d = Math.abs(rect.top + rect.height / 2 - mid);
        if (d < bestDist) {
          bestDist = d;
          best = i;
        }
      }
      if (best >= 0) setIndex((cur) => (cur === best ? cur : best));
      if (!isSeekingRef.current) {
        const maxScroll = el.scrollHeight - el.clientHeight;
        const n = maxScroll > 0 ? Math.min(1, Math.max(0, el.scrollTop / maxScroll)) : 0;
        setNorm(n);
      }
    });
  }, []);

  // Sync the shared scroll fraction when (re)entering vertical mode.
  useEffect(() => {
    if (!verticalRef.current) return;
    const el = listRef.current;
    if (el) {
      const maxScroll = el.scrollHeight - el.clientHeight;
      const n = maxScroll > 0 ? Math.min(1, Math.max(0, el.scrollTop / maxScroll)) : 0;
      setNorm(n);
    }
  }, [direction]);

  // Persist per-page orientation corrections for this gallery.
  useEffect(() => {
    if (!Object.keys(adjMap).length) return;
    try {
      localStorage.setItem(ADJ_STORAGE_KEY(item.gid), JSON.stringify(adjMap));
    } catch {
      /* ignore quota / storage errors */
    }
  }, [adjMap, item.gid]);

  // Immersive toolbar: fade the bar out after 1s of idle in vertical fullscreen;
  // pointer / wheel activity (or the T key) brings it back.
  useEffect(() => {
    if (!verticalRef.current) return;
    const reveal = () => {
      setBarHidden(false);
      if (idleTimerRef.current != null) clearTimeout(idleTimerRef.current);
      if (document.fullscreenElement) {
        idleTimerRef.current = window.setTimeout(() => setBarHidden(true), 1000);
      } else {
        idleTimerRef.current = null;
      }
    };
    window.addEventListener("pointermove", reveal);
    window.addEventListener("wheel", reveal);
    reveal();
    return () => {
      if (idleTimerRef.current != null) clearTimeout(idleTimerRef.current);
      window.removeEventListener("pointermove", reveal);
      window.removeEventListener("wheel", reveal);
    };
  }, [direction]);

  const onWheel = useCallback((e: React.WheelEvent) => {
    if (!e.ctrlKey) return;
    e.preventDefault();
    setZoom("custom");
    setScale((s) => Math.max(20, Math.min(500, s - (e.deltaY > 0 ? 10 : -10))));
  }, []);

  const onPointerDown = useCallback((e: React.PointerEvent) => {
    const el = listRef.current;
    if (!el) return;
    if (e.target instanceof Element && e.target.closest("button")) return;
    if (e.buttons === 1) {
      clickStart.current = { x: e.clientX, y: e.clientY };
      drag.current = { x: e.clientX, y: e.clientY, sl: el.scrollLeft, st: el.scrollTop };
      el.setPointerCapture(e.pointerId);
    }
  }, []);

  const onPointerMove = useCallback((e: React.PointerEvent) => {
    const el = listRef.current;
    if (!el || !drag.current) return;
    el.scrollLeft = drag.current.sl - (e.clientX - drag.current.x);
    el.scrollTop = drag.current.st - (e.clientY - drag.current.y);
  }, []);

  // A single-click on the left/right third turns the page in pager modes; two
  // clicks within DOUBLE_TAP_MS toggle fit_width <-> fit_screen (SXJ-style).
  // The first turn is deferred so a follow-up click can upgrade to a double-click.
  const onPointerUp = useCallback(
    (e: React.PointerEvent) => {
      const start = clickStart.current;
      clickStart.current = null;
      const wasDragging = Boolean(drag.current);
      drag.current = null;

      let target: "prev" | "next" | null = null;
      if (!verticalRef.current && start && !wasDragging) {
        const dx = e.clientX - start.x;
        const dy = e.clientY - start.y;
        if (Math.hypot(dx, dy) <= CLICK_DRAG_THRESHOLD) {
          const el = listRef.current;
          if (el) {
            const rect = el.getBoundingClientRect();
            const relX = (e.clientX - rect.left) / rect.width;
            if (relX < 1 / 3) target = direction === "rtl" ? "next" : "prev";
            else if (relX > 2 / 3) target = direction === "rtl" ? "prev" : "next";
          }
        }
      }
      if (!target) return;

      const now = Date.now();
      if (now - lastTapRef.current < DOUBLE_TAP_MS) {
        // Second tap of a double-click: cancel the pending turn, zoom instead.
        lastTapRef.current = 0;
        if (turnTimerRef.current != null) {
          clearTimeout(turnTimerRef.current);
          turnTimerRef.current = null;
        }
        setZoom((z) => (z === "fit_width" ? "fit_screen" : "fit_width"));
        return;
      }

      lastTapRef.current = now;
      pendingTargetRef.current = target;
      if (turnTimerRef.current != null) clearTimeout(turnTimerRef.current);
      turnTimerRef.current = window.setTimeout(() => {
        turnTimerRef.current = null;
        lastTapRef.current = 0;
        const t = pendingTargetRef.current;
        pendingTargetRef.current = null;
        if (!t || verticalRef.current) return;
        goto(t === "prev" ? indexRef.current - 1 : indexRef.current + 1);
      }, DOUBLE_TAP_MS + 40);
    },
    [direction, goto],
  );

  const onDirectionChange = useCallback((e: React.ChangeEvent<HTMLSelectElement>) => {
    const v = e.currentTarget.value as Direction;
    setDirection(v);
    settingsSet("reading_direction", v).catch(() => undefined);
  }, []);

  const onZoomChange = useCallback((e: React.ChangeEvent<HTMLSelectElement>) => {
    const v = e.currentTarget.value as Zoom;
    setZoom(v);
    settingsSet("zoom_mode", v).catch(() => undefined);
  }, []);

  // Clean up rAF + pending turn timers on unmount.
  useEffect(
    () => () => {
      if (scrollRaf.current != null) cancelAnimationFrame(scrollRaf.current);
      if (turnTimerRef.current != null) clearTimeout(turnTimerRef.current);
    },
    [],
  );

  const displayIndex = ready || pageFailed ? index : heldPage ?? index;
  const contentImg = images[displayIndex];

  // Vertical renders a sliding, contiguous window around the current page so the
  // DOM count stays bounded no matter how far into a long gallery we scroll.
  const verticalPages = (() => {
    if (!vertical) return [];
    const loadedIdx = Object.keys(images).map(Number);
    const maxLoaded = Math.min(index + forwardPreload + 2, loadedIdx.length ? Math.max(...loadedIdx) : index);
    const lo = Math.max(0, index - VERT_BEHIND);
    const hi = Math.min(item.pages - 1, Math.max(index + forwardPreload, maxLoaded + 7));
    const out: { i: number; state: "loaded" | "failed" | "loading" }[] = [];
    for (let i = lo; i <= hi; i++) {
      const state = images[i] !== undefined ? "loaded" : failed.has(i) ? "failed" : "loading";
      out.push({ i, state });
    }
    return out;
  })();

  // Bound memory: evict far images in pager mode; in vertical prune to the
  // rendered window.
  useEffect(() => {
    if (verticalRef.current) {
      const loadedIdx = Object.keys(images).map(Number);
      // Never extend the scroll window to a distant thumbnail or old jump target.
      if (thumbOpen && loadedIdx.length <= VERT_BEHIND + forwardPreload + 9) return;
      if (loadedIdx.every(i => i >= index - VERT_BEHIND && i <= index + forwardPreload + 9)) return;
      const maxLoaded = Math.min(index + forwardPreload + 2, loadedIdx.length ? Math.max(...loadedIdx) : index);
      const lo = Math.max(0, index - VERT_BEHIND);
      const hi = Math.min(item.pages - 1, Math.max(index + forwardPreload, maxLoaded + 7));
      setImages((prev) => {
        let changed = false;
        const next: Record<number, string> = {};
        for (const k of Object.keys(prev)) {
          const n = Number(k);
          if (n >= lo && n <= hi) next[n] = prev[n];
          else changed = true;
        }
        return changed ? next : prev;
      });
    } else {
      setImages((prev) => {
        const keys = Object.keys(prev).map(Number);
        if (keys.length <= MAX_PAGER_PAGES && keys.every(k => Math.abs(k - index) < MAX_PAGER_PAGES || k === heldPage)) return prev;
        const sorted = [...keys].sort((a, b) => Math.abs(a - index) - Math.abs(b - index));
        const keep = new Set(sorted.filter(k => Math.abs(k - index) < MAX_PAGER_PAGES).slice(0, MAX_PAGER_PAGES));
        if (heldPage !== undefined) keep.add(heldPage);
        if (keys.every(k => keep.has(k))) return prev;
        const next: Record<number, string> = {};
        for (const k of keys) if (keep.has(k)) next[k] = prev[k];
        return next;
      });
    }
  }, [item.pages, index, images, forwardPreload, vertical, heldPage, thumbOpen]); // eslint-disable-line react-hooks/exhaustive-deps

  useLayoutEffect(() => resources.commit(images), [resources, images]);

  // Vertical forward prefetch: when the reader nears the bottom of the loaded
  // window, fetch the next pages so scrolling stays continuous.
  useEffect(() => {
    if (background || !verticalRef.current || forwardPreload === 0) return;
    const sentinel = sentinelRef.current;
    const el = listRef.current;
    if (!sentinel || !el) return;
    const io = new IntersectionObserver(
      ([entry]) => {
        if (entry.isIntersecting) void loadRange(Math.max(0, indexRef.current + forwardPreload - 2), "ahead");
      },
      { root: el, rootMargin: "600px 0px" },
    );
    io.observe(sentinel);
    return () => io.disconnect();
  }, [loadRange, item.pages, vertical, forwardPreload, background]); // eslint-disable-line react-hooks/exhaustive-deps

  // Pager (ltr/rtl) forward prefetch: keep a warm run of pages ahead of the
  // current one using the same shared `forwardPreload` budget as vertical, so
  // turning pages stays smooth. Self-limits to the loaded head.
  useEffect(() => {
    if (background || verticalRef.current || pagerPrefetchRef.current || forwardPreload === 0) return;
    // A restore already replenishes the nearby window. Avoid fetching an entire
    // batch of remote page links again before the reader turns a page.
    if (pausedAt.current === index && resources.loaded.has(index)) return;
    pausedAt.current = undefined;
    const session = resources.generation;
    let head = index;
    for (const v of resources.loaded) if (v > head) head = v;
    // Let the index-following load do its job first; prefetch the next budget
    // only once the current page has caught up to the loaded head.
    if (head - index >= 1) return;
    const from = index + 1;
    const to = Math.min(item.pages - 1, index + forwardPreload + 2);
    pagerPrefetchRef.current = true;
    (async () => {
      try {
        for (let c = from; c <= to; c += 3) {
          if (session !== resources.generation || verticalRef.current || Math.abs(indexRef.current - index) > forwardPreload + 2) break;
          await loadRange(c, "ahead");
        }
      } finally {
        if (resources.generation === session) pagerPrefetchRef.current = false;
      }
    })();
  }, [index, item.pages, forwardPreload, loadRange, background]); // eslint-disable-line react-hooks/exhaustive-deps

  function imgStyleFor(zoomMode: Zoom): React.CSSProperties {
    switch (zoomMode) {
      case "original":
        return { width: "auto", maxWidth: "none", height: "auto" };
      case "fit_height":
        return { maxHeight: "100%", maxWidth: "100%", height: "100%", objectFit: "contain" };
      case "fit_screen":
        return { maxWidth: "100%", maxHeight: "100%", width: "100%", height: "100%", objectFit: "contain" };
      case "custom":
        return { width: `${scale}%`, height: "auto", maxWidth: "none" };
      default:
        return { maxWidth: "100%", maxHeight: "100%", height: "auto" };
    }
  }

  // Merge per-page orientation correction (rotate / mirror) into image styles.
  function adjStyleFor(adj: { rot: number; flip: boolean } | undefined): React.CSSProperties {
    if (!adj || (!adj.rot && !adj.flip)) return {};
    return { transform: `rotate(${adj.rot}deg)${adj.flip ? " scaleX(-1)" : ""}`, transformOrigin: "center" };
  }

  return (
    <div className={fullscreen ? "reader reader-fullscreen" : "reader"}>
      <div
        className={"reader-toolbar" + (barHidden ? " reader-toolbar-hidden" : "")}
        onMouseEnter={() => setBarHidden(false)}
      >
        <button onClick={onBack}>← 退出</button>
        <b>{index + 1} / {item.pages}</b>
        <input
          className={"reader-slider" + (vertical ? " reader-slider-cont" : "")}
          type="range"
          min={0}
          max={vertical ? 1000 : Math.max(0, item.pages - 1)}
          value={vertical ? Math.round(norm * 1000) : index}
          onInput={(e) => {
            const v = Number(e.currentTarget.value);
            if (vertical) {
              isSeekingRef.current = true;
              const k = Math.min(1, Math.max(0, v / 1000));
              setNorm(k);
              applyNorm(k);
            } else {
              goto(v);
            }
          }}
          onPointerUp={() => {
            isSeekingRef.current = false;
          }}
          onPointerCancel={() => {
            isSeekingRef.current = false;
          }}
          aria-label={vertical ? "连续定位" : "跳转页码"}
        />
        <select value={direction} onChange={onDirectionChange}>
          {Object.entries(PORTS).map(([v, l]) => (
            <option key={v} value={v}>
              {l}
            </option>
          ))}
        </select>
        <select value={zoom} onChange={onZoomChange}>
          <option value="original">原尺寸</option>
          <option value="fit_width">适配宽</option>
          <option value="fit_height">适配高</option>
          <option value="fit_screen">适配屏幕</option>
          <option value="custom">固定缩放</option>
        </select>
        {zoom === "custom" && (
          <label className="reader-scale">
            <input
              type="range"
              min={20}
              max={500}
              value={scale}
              onChange={(e) => setScale(Number(e.currentTarget.value))}
            />
            {scale}%
          </label>
        )}
        <button onClick={toggleFs}>{fullscreen ? "退出全屏" : "全屏"}</button>
        {pageFailed && <span className="reader-status">{STATUS_TEXT.error}</span>}
      </div>

      <div
        ref={listRef}
        className={"reader-viewport" + (vertical ? " reader-vertical" : "")}
        onScroll={onScroll}
        onWheel={onWheel}
        onPointerDown={onPointerDown}
        onPointerMove={onPointerMove}
        onPointerUp={onPointerUp}
      >
        {vertical ? (
          <>
            {verticalPages.map(({ i, state }) =>
              state === "loaded" ? (
                <img
                  key={i}
                  data-index={i}
                  src={images[i]}
                  alt={`第 ${i + 1} 页`}
                  className="reader-img-v"
                  style={{ ...imgStyleFor(zoom), ...adjStyleFor(adjMap[i]) }}
                />
              ) : state === "failed" ? (
                <div key={i} data-index={i} className="reader-fail-block">
                  <p>第 {i + 1} 页加载失败</p>
                  <button onClick={retry}>重试</button>
                </div>
              ) : (
                <LoadingIndicator
                  key={i}
                  className="reader-loading-block"
                  page={i}
                  percent={progress[i]}
                  label={`第 ${i + 1} 页加载中`}
                />
              ),
            )}
            <div ref={sentinelRef} className="reader-sentinel" aria-hidden="true" />
          </>
        ) : contentImg ? (
          <img src={contentImg} alt={`第 ${displayIndex + 1} 页`} className="reader-img" style={{ ...imgStyleFor(zoom), ...adjStyleFor(adjMap[displayIndex]) }} />
        ) : failed.has(index) ? (
          <div className="reader-fail">
            <p>{restricted.current || "图片加载失败（该页可能受限或网络异常）"}</p>
            <button onClick={retry}>重试</button>
          </div>
        ) : (
          <LoadingIndicator className="reader-loading" percent={progress[index]} />
        )}
      </div>
      {vertical && (
        <div className="reader-thumbstrip">
          <button
            className="reader-thumb-toggle"
            onClick={() => setThumbOpen((o) => !o)}
            title={thumbOpen ? "收起缩略图" : "展开缩略图"}
          >
            {thumbOpen ? "›" : "‹"}
          </button>
          {thumbOpen && (
            <div className="reader-thumb-list">
              {Array.from({ length: item.pages }, (_, i) => (
                <button
                  key={i}
                  className={"reader-thumb" + (i === index ? " reader-thumb-cur" : "")}
                  title={`第 ${i + 1} 页`}
                  onMouseEnter={() => {
                    if (!images[i] && !failed.has(i)) loadRange(i, "hover");
                  }}
                  onClick={() => goto(i)}
                >
                  {images[i] ? <img src={images[i]} alt="" loading="lazy" /> : <span>{i + 1}</span>}
                </button>
              ))}
            </div>
          )}
        </div>
      )}
      <div className="reader-progress">
        <div style={{ width: `${(vertical ? norm : (index + 1) / item.pages) * 100}%` }} />
        {vertical && <span className="reader-progress-label">{Math.round(norm * 100)}%</span>}
      </div>
    </div>
  );
}
