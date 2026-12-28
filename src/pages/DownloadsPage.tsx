import { DownloadRate } from "./DownloadRate";
import { useSite } from "../lib/Site";
import { galleryUrl } from "../lib/session";
import { useLayoutEffect, useCallback, useEffect, useMemo, useRef, useState } from "react";
import {
  downloadDelete,
  downloadList,
  downloadRelabel,
  downloadResume,
  downloadStop,
  onDownloadChanged,
  onDownloadProgress,
  settingsGet,
} from "../lib/api";
import type { GalleryItem } from "../types";
import type { DownloadItem } from "../lib/types";
import { RemoteImg } from "../components/RemoteImg";
import "./downloads.css";

const DEFAULT_PAGE_SIZE = 9;
const DEFAULT_LABEL = "默认";
// Kept in memory only, so search text never goes to disk.
const position = {label:DEFAULT_LABEL, keyword:"", page:0, top:0, status:"",size:DEFAULT_PAGE_SIZE};

const STATE_TEXT: Record<string, string> = {
  none: "未开始",
  paused: "已暂停",
  wait: "等待",
  downloading: "下载中",
  finished: "已完成",
  failed: "失败已停止",
};

export function DownloadsPage({ onOpen }: { onOpen?: (item: GalleryItem) => void }) {
  const site = useSite();
  const [showFailures, setShowFailures] = useState(false);
  const [items, setItems] = useState<DownloadItem[]>([]);
  const [loading, setLoading] = useState(true);
  const [error, setError] = useState<string | null>(null);
  const [labelFilter, setLabelFilter] = useState<string>(position.label);
  const [keyword, setKeyword] = useState(position.keyword);
  const [status,setStatus]=useState(position.status);
  const [ready,setReady]=useState(false);
  const [page, setPage] = useState(position.page);
  const [busy, setBusy] = useState<number | null>(null);
  const [busyAll, setBusyAll] = useState(false);
  const [selecting, setSelecting] = useState(false);
  const [selected, setSelected] = useState<Set<number>>(new Set());
  const [relabelFor, setRelabelFor] = useState<number[] | null>(null);
  const [deleteFor, setDeleteFor] = useState<number[] | null>(null);
  const [showThumb, setShowThumb] = useState(false);
  const [pageSize, setPageSize] = useState(position.size);

  useEffect(() => {
    settingsGet()
      .then((s) => {
        setShowThumb(!!s.download_show_thumb);
        setPageSize(
          Number.isFinite(s.download_list_page_size) && s.download_list_page_size > 0
            ? Math.max(1, Math.round(s.download_list_page_size))
            : DEFAULT_PAGE_SIZE,
        );
      })
      .catch(() => {}).finally(()=>setReady(true));
  }, []);

  const refresh = useCallback(() => {
    downloadList()
      .then((list) => {
        setItems(list);
        setError(null);
      })
      .catch((e) => setError(String(e)))
      .finally(() => setLoading(false));
  }, []);

  useEffect(() => {
    refresh();
  }, [refresh]);

  useEffect(() => {
    let un: (() => void) | undefined;
    let unP: (() => void) | undefined;
    onDownloadChanged((payload) => {
      if (Array.isArray(payload)) {
        setItems(payload);
      } else {
        refresh();
      }
      setError(null);
    }).then((u) => (un = u));
    onDownloadProgress((p) => {
      setItems((prev) =>
        prev.map((it) =>
          it.gid === p.gid ? { ...it, complete: p.complete, total: p.total } : it,
        ),
      );
    }).then((u) => (unP = u));
    return () => {
      un?.();
      unP?.();
    };
  }, [refresh]);

  const labels = useMemo(() => {
    const set = new Set(items.map((i) => i.label || DEFAULT_LABEL));
    return Array.from(set).sort();
  }, [items]);

  useEffect(() => {
    if (!loading && labelFilter && !labels.includes(labelFilter)) setLabelFilter(DEFAULT_LABEL);
  }, [labels, labelFilter, loading]);

  const filtered = useMemo(() => {
    const kw = keyword.trim().toLowerCase();
    return items.filter((i) => {
      const inLabel = (i.label || DEFAULT_LABEL) === labelFilter;
      if (labelFilter && !inLabel) return false;
      if (status && i.state !== status) return false;
      if (!kw) return true;
      return (
        i.title.toLowerCase().includes(kw) ||
        i.label.toLowerCase().includes(kw) ||
        String(i.gid).includes(kw)
      );
    });
  }, [items, labelFilter, keyword,status]);

  const failures = items.filter((it) => it.state === "failed" || it.failures?.length);
  const pageCount = Math.max(1, Math.ceil(filtered.length / pageSize));
  const scrollArea = useRef<HTMLDivElement>(null);
  const safePage = Math.min(page, pageCount - 1);
  useLayoutEffect(()=>{
    if(loading || !ready || !scrollArea.current)return;
    const same=position.page===safePage && position.label===labelFilter && position.keyword===keyword && position.status===status && position.size===pageSize;
    const el=scrollArea.current;
    el.scrollTop=same?position.top:0;
    Object.assign(position,{page:safePage,label:labelFilter,keyword,status,size:pageSize,top:el.scrollTop});
    if(page!==safePage)setPage(safePage);
    return ()=>{position.top=el.scrollTop};
  },[loading,ready,safePage,page,pageSize,labelFilter,keyword,status]);
  const visible = useMemo(
    () => filtered.slice(safePage * pageSize, safePage * pageSize + pageSize),
    [filtered, safePage, pageSize],
  );



  const run = useCallback((gid: number, p: Promise<unknown>) => {
    setBusy(gid);
    p.catch((e) => setError(String(e))).finally(() => setBusy(null));
  }, []);

  const runBatch = useCallback((ops: Array<() => Promise<unknown>>) => {
    if (!ops.length) return;
    setBusyAll(true);
    Promise.all(ops.map((fn) => Promise.resolve().then(fn)))
      .catch((e) => setError(String(e)))
      .finally(() => setBusyAll(false));
  }, []);

  const current = items.find(i => i.state === "downloading");
  const stats = useMemo(() => {
    const total = items.length;
    const completed = items.filter((i) => i.state === "finished").length;
    const active = items.filter((i) => i.state === "downloading").length;
    const waiting = items.filter((i) => i.state === "wait").length;
    return { total, completed, active, waiting };
  }, [items]);

  const selectedGids = useMemo(
    () => items.filter((i) => selected.has(i.gid)),
    [items, selected],
  );

  const toggle = (gid: number) =>
    setSelected((prev) => {
      const next = new Set(prev);
      if (next.has(gid)) next.delete(gid);
      else next.add(gid);
      return next;
    });

  const selectAll = () => {
    const next = new Set(selected);
    filtered.forEach((i) => next.add(i.gid));
    setSelected(next);
  };

  const clearSel = () => setSelected(new Set());

  const batchStart = () => {
    setError(null);
    runBatch(
      selectedGids
        .filter((i) => i.state === "paused" || i.state === "failed" || i.state === "none")
        .map((i) => () => downloadResume(i.gid)),
    );
  };
  const batchStop = () => {
    setError(null);
    runBatch(
      selectedGids
        .filter((i) => i.state === "downloading" || i.state === "wait")
        .map((i) => () => downloadStop(i.gid)),
    );
  };
  const batchDelete = () => {
    if (!selectedGids.length) return;
    setDeleteFor(selectedGids.map((i) => i.gid));
  };
  const confirmDelete = (erase: boolean) => {
    if (!deleteFor?.length) return;
    setError(null);
    runBatch(deleteFor.map((gid) => () => downloadDelete(gid, erase)));
    setDeleteFor(null);
    setSelected(prev => new Set([...prev].filter(id => !deleteFor.includes(id))));
  };
  const batchRelabel = () => {
    if (selectedGids.length) setRelabelFor(selectedGids.map((i) => i.gid));
  };

  const applyRelabel = (gids: number[], label: string) => {
    runBatch(gids.map((g) => () => downloadRelabel(g, label)));
    setRelabelFor(null);
    setSelected(prev => new Set([...prev].filter(id => !gids.includes(id))));
  };

  const relabelCurrent =
    relabelFor && relabelFor.length === 1
      ? (items.find((i) => i.gid === relabelFor[0])?.label ?? "")
      : null;


  return (
    <section className="page downloads">
      <div className="dl-scroll" ref={scrollArea}>
      <h1 className="page-title">下载</h1>

      <div className="dl-stats">
        {[["","共",stats.total],["finished","已完成",stats.completed],["downloading","下载中",stats.active],["wait","等待",stats.waiting],
          ["paused","已暂停",items.filter(i=>i.state==="paused").length],["failed","失败",items.filter(i=>i.state==="failed").length]
        ].map(([key,title,count])=><button key={key} aria-pressed={status===key} onClick={()=>{
          setStatus(String(key));setLabelFilter("");setKeyword("");setPage(0);scrollArea.current?.scrollTo(0,0);
        }}>{title} {count}</button>)}
        <DownloadRate key={current?.gid} task={current} />
      </div>

      <div className="dl-toolbar">
        <div className="dl-labels">
          <button className={labelFilter?"dl-label":"dl-label active"} onClick={()=>{setLabelFilter("");setPage(0)}}>全部标签</button>
          <button
            className={`dl-label ${labelFilter === DEFAULT_LABEL && !keyword ? "active" : ""}`}
            onClick={() => {
              setLabelFilter(DEFAULT_LABEL);
              setPage(0);
            }}
          >
            {DEFAULT_LABEL}
            <span className="dl-count">
              {items.filter((i) => (i.label || DEFAULT_LABEL) === DEFAULT_LABEL).length}
            </span>
          </button>
          {labels
            .filter((l) => l !== DEFAULT_LABEL)
            .map((l) => (
              <button
                key={l}
                className={`dl-label ${labelFilter === l ? "active" : ""}`}
                onClick={() => {
                  setLabelFilter(l);
                  setPage(0);
                }}
              >
                {l}
                <span className="dl-count">
                  {items.filter((i) => (i.label || DEFAULT_LABEL) === l).length}
                </span>
              </button>
            ))}
        </div>
        <input
          className="dl-search"
          placeholder="搜索标题 / 标签 / gid…"
          value={keyword}
          onChange={(e) => {
            setKeyword(e.target.value);
            setPage(0);
          }}
        />
      </div>

      {error && (
        <div className="state">
          <p>{error}</p>
          <button onClick={refresh}>重试</button>
        </div>
      )}
      {!error && loading && <div className="state">加载下载列表…</div>}
      {!error && !loading && filtered.length === 0 && (
        <div className="state">
          <p>{keyword || status || labelFilter !== DEFAULT_LABEL ? "没有匹配的下载" : "还没有下载。可在画廊详情页点击「下载」加入队列。"}</p>
        </div>
      )}

      <div className="dl-list">
        {visible.map((d) => (
          <DownloadRow
            key={d.gid}
            item={d}
            busy={busy === d.gid || busyAll}
            selecting={selecting}
            checked={selected.has(d.gid)}
            showThumb={showThumb}
            onToggle={() => toggle(d.gid)}
            onStart={() =>
              run(d.gid, downloadResume(d.gid))
            }
            onStop={() => run(d.gid, downloadStop(d.gid))}
            onDelete={() => setDeleteFor([d.gid])}
            onRelabel={() => setRelabelFor([d.gid])}
            onOpen={() => onOpen?.(toGalleryItem(d, site))}
          />
        ))}
      </div>

      </div>
      <footer className="pagination dl-pagination">
          <div className="pagination-buttons">
            <button disabled={safePage <= 0} onClick={() => setPage(0)}>«</button>
            <button disabled={safePage <= 0} onClick={() => setPage(safePage - 1)}>‹</button>
            <span className="pagination-pos">{safePage + 1} / {pageCount}</span>
            <button disabled={safePage >= pageCount - 1} onClick={() => setPage(safePage + 1)}>›</button>
            <button disabled={safePage >= pageCount - 1} onClick={() => setPage(pageCount - 1)}>»</button>
          </div>
        <div className="dl-footer-actions">
          {selecting && (
            <div className="dl-batchbar" role="group" aria-label="批量操作">
              <span className="dl-batch-count" aria-live="polite">已选 {selectedGids.length} 项</span>
              <button disabled={busyAll || !selectedGids.some(i => ["paused", "failed", "none"].includes(i.state))} onClick={batchStart}>继续</button>
              <button disabled={busyAll || !selectedGids.some(i => ["downloading", "wait"].includes(i.state))} onClick={batchStop}>暂停</button>
              <button disabled={busyAll || !selectedGids.length} onClick={batchRelabel}>改标签</button>
              <button className="danger" disabled={busyAll || !selectedGids.length} onClick={batchDelete}>删除</button>
              <button disabled={busyAll || !filtered.length} onClick={selectAll}>全选</button>
            </div>
          )}
          <button className={selecting ? "dl-label active" : "dl-label"} aria-expanded={selecting}
            onClick={() => { clearSel(); setSelecting(!selecting); }}>
            {selecting ? "取消选择" : "批量选择"}
          </button>
          <button className="dl-label" disabled={!failures.length} onClick={() => setShowFailures(true)}>
            失败详情（{failures.length}）
          </button>
        </div>
      </footer>
      {showFailures && (
        <div className="dl-modal-backdrop" onMouseDown={() => setShowFailures(false)}>
          <div className="dl-modal dl-failures" role="dialog" aria-modal="true" aria-label="失败详情"
            onMouseDown={(e) => e.stopPropagation()}
            onKeyDown={(e) => { if (e.key === "Escape") setShowFailures(false); }}>
            <div className="dl-modal-title">失败详情
              <button autoFocus className="dl-label" onClick={() => setShowFailures(false)}>关闭</button>
            </div>
            <div className="dl-failure-list">
              {!failures.length && <p>暂无失败记录</p>}
              {failures.map((item) => (
                <section key={item.gid}>
                  <strong>{item.title}（{item.complete}/{item.total}）</strong>
                  {item.failures?.length ? item.failures.map((f) => (
                    <div key={f.page}>第 {f.page} 页 · {f.reason} · 本轮重试 {f.retries} 次</div>
                  )) : <div>暂无单页失败记录</div>}
                </section>
              ))}
            </div>
          </div>
        </div>
      )}

      <RelabelDialog
        open={relabelFor !== null}
        labels={[DEFAULT_LABEL, ...labels.filter((l) => l !== DEFAULT_LABEL)]}
        current={relabelCurrent}
        onSubmit={(label) => relabelFor && applyRelabel(relabelFor, label)}
        onClose={() => setRelabelFor(null)}
      />
      <DeleteDialog
        open={deleteFor !== null}
        count={deleteFor?.length ?? 0}
        onConfirm={confirmDelete}
        onClose={() => setDeleteFor(null)}
      />
    </section>
  );
}

function DownloadRow({
  item,
  busy,
  selecting,
  checked,
  showThumb,
  onToggle,
  onStart,
  onStop,
  onDelete,
  onRelabel,
  onOpen,
}: {
  item: DownloadItem;
  busy: boolean;
  selecting: boolean;
  checked: boolean;
  showThumb: boolean;
  onToggle: () => void;
  onStart: () => void;
  onStop: () => void;
  onDelete: () => void;
  onRelabel: () => void;
  onOpen: () => void;
}) {
  const pct = item.total > 0 ? Math.round((item.complete / item.total) * 100) : 0;
  const active = item.state === "downloading";
  return (
    <div className={`dl-row${selecting ? " selectable" : ""}${checked ? " selected" : ""}`}
      onClick={selecting ? e => {
        if (!(e.target as Element).closest(".dl-row-actions, .dl-badge")) onToggle();
      } : undefined}>
      {showThumb && (
        <div className="dl-thumb">
          {item.thumb ? (
            <RemoteImg url={item.thumb} alt="" loading="lazy" />
          ) : (
            <div className="dl-thumb-placeholder" />
          )}
        </div>
      )}
      <div className="dl-row-main">
        <button type="button" className="dl-row-title" title={item.title} aria-pressed={selecting ? checked : undefined} onClick={selecting ? undefined : onOpen}>
          {item.title}
        </button>
        <div className={`dl-badge ${active ? "active" : item.state}`}>
          {STATE_TEXT[item.state] ?? item.state}
        </div>
      </div>
      <div className="dl-progress">
        <div className="dl-progress-bar">
          <div
            className={`dl-progress-fill ${active ? "active" : ""}`}
            style={{ width: `${pct}%` }}
          />
        </div>
        <span className="dl-progress-text">
          {item.complete} / {item.total} 页（{pct}%）
        </span>
      </div>
      <div className="dl-row-actions">
        {item.state === "failed" || item.state === "paused" || item.state === "none" ? (
          <button className="primary" onClick={onStart} disabled={busy}>继续</button>
        ) : active || item.state === "wait" ? (
          <button onClick={onStop} disabled={busy}>暂停</button>
        ) : item.state === "finished" ? (
          <button title="检查已有图片并补下载缺页" onClick={onStart} disabled={busy}>校验补缺</button>
        ) : null}
        <button onClick={onRelabel} disabled={busy}>改标签</button>
        <button onClick={onDelete} disabled={busy}>删除</button>
      </div>
    </div>
  );
}

function DeleteDialog({
  open,
  count,
  onConfirm,
  onClose,
}: {
  open: boolean;
  count: number;
  onConfirm: (erase: boolean) => void;
  onClose: () => void;
}) {
  const [erase, setErase] = useState(false);
  useEffect(() => {
    if (open) setErase(false);
  }, [open]);
  if (!open) return null;
  return (
    <div className="dl-modal-backdrop" onMouseDown={onClose}>
      <div className="dl-modal" onMouseDown={(e) => e.stopPropagation()}>
        <div className="dl-modal-title">删除{count > 1 ? `（${count} 项）` : "下载"}</div>
        <p className="dl-delete-hint">确认后将从列表中移除记录；勾选下方选项可一并删除已下载文件。</p>
        <div className="dl-delete-footer">
          <label className="dl-delete-erase">
            <input type="checkbox" checked={erase} onChange={(e) => setErase(e.target.checked)} />
            同时删除已下载文件
          </label>
          <div className="dl-delete-actions">
            <button onClick={onClose}>取消</button>
            <button className="danger" onClick={() => onConfirm(erase)}>确认</button>
          </div>
        </div>
      </div>
    </div>
  );
}

function RelabelDialog({
  open,
  labels,
  current,
  onSubmit,
  onClose,
}: {
  open: boolean;
  labels: string[];
  current: string | null;
  onSubmit: (label: string) => void;
  onClose: () => void;
}) {
  const [text, setText] = useState("");
  useEffect(() => {
    if (open) setText("");
  }, [open]);
  if (!open) return null;
  const trimmed = text.trim();
  const apply = (label: string) => {
    onSubmit(label);
    onClose();
  };
  const create = () => {
    if (trimmed) apply(trimmed);
  };
  return (
    <div className="dl-modal-backdrop" onMouseDown={onClose}>
      <div className="dl-modal" onMouseDown={(e) => e.stopPropagation()}>
        <div className="dl-modal-title">修改标签</div>
        <div className="dl-modal-labels">
          {labels.map((l) => (
            <button
              key={l}
              className={`dl-modal-label${l === current ? " active" : ""}`}
              onClick={() => apply(l)}
            >
              {l}
            </button>
          ))}
        </div>
        <div className="dl-modal-new">
          <input
            autoFocus
            className="dl-modal-input"
            placeholder="新建标签…"
            value={text}
            onChange={(e) => setText(e.target.value)}
            onKeyDown={(e) => e.key === "Enter" && create()}
          />
          <button onClick={create} disabled={!trimmed}>新建</button>
        </div>
        <button className="dl-modal-close" onClick={onClose}>关闭</button>
      </div>
    </div>
  );
}

function toGalleryItem(d: DownloadItem, site: number): GalleryItem {
  return {
    gid: d.gid,
    token: d.token,
    title: d.title,
    thumb: d.thumb || undefined,
    category: "",
    posted: "",
    uploader: "",
    rating: -1,
    pages: d.total,
    thumbWidth: 250,
    thumbHeight: 350,
    tags: [],
    url: d.url || galleryUrl(site, d.gid, d.token),
  };
}
