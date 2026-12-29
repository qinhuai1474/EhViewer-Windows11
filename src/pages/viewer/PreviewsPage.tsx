import { Skeleton } from "../../components/Skeleton";
import { PageButtons } from "../../components/Pagination";
import { useSitePreferences } from "../../lib/Site";
import { useCallback, useEffect, useState } from "react";
import type { GalleryItem } from "../../types";
import type { PreviewItem } from "../../lib/types";
import { getPreviewSet } from "../../lib/api";
import { RemoteThumb } from "../../components/RemoteThumb";
import "./viewer.css";



interface Props {
  item: GalleryItem;
  onBack: () => void;
  onRead: (index: number) => void;
}

export function PreviewsPage({ item, onBack, onRead }: Props) {
  const { site, showJpn } = useSitePreferences();
  const [pv, setPv] = useState<PreviewItem[]>([]);
  const [page, setPage] = useState(0);
  const [loading, setLoading] = useState(true);
  const [error, setError] = useState<string | null>(null);

  const [perPage, setPerPage] = useState(0);
  const totalPreviewPages = perPage ? Math.max(1, Math.ceil(item.pages / perPage)) : 1;

  const load = useCallback(
    async (p: number) => {
      setLoading(true);
      setError(null);
      try {
        const list = await getPreviewSet(site, item.gid, item.token, p);
        if (!list.length) throw new Error("预览列表为空");
        if (p === 0) setPerPage(list.length);
        setPv(list);
        setPage(p);
      } catch (e) {
        setError(String(e));
      } finally {
        setLoading(false);
      }
    },
    [site, item.gid, item.token],
  );

  useEffect(() => {
    load(0);
  }, [load]);

  return (
    <section className="page v-previews">
      <div className="v-head">
        <button className="back" onClick={onBack}>← 返回详情</button>
        <span className="v-dim">{(showJpn && item.titleJpn?.trim()) || item.title}</span>
      </div>
      <h1 className="page-title">缩略图</h1>

      {error ? (
        <div className="state"><p>{error}</p><button onClick={() => load(page)}>重试</button></div>
      ) : loading ? (
        <Skeleton view="previews" count={perPage || Math.min(item.pages || 24, 24)} />
      ) : pv.length === 0 ? (
        <div className="state">没有缩略图</div>
      ) : (
        <div className="v-pv-grid">
          {pv.map((p) => (
            <button key={p.index} className="v-pv-item" onClick={() => onRead(p.index)} title={`第 ${p.index + 1} 页`}>
              <RemoteThumb
                url={p.imageUrl}
                alt=""
                x={p.xOffset}
                y={p.yOffset}
                w={p.clipWidth}
                h={p.clipHeight}
                loading="lazy"
              />
              <span>{p.index + 1}</span>
            </button>
          ))}
        </div>
      )}

      <div className="pagination">
        <PageButtons page={page} pages={totalPreviewPages} onPage={load} loading={loading} />
        <button className="primary" disabled={loading || !pv.length} onClick={() => onRead(pv[0].index)}>从此页开始阅读</button>
      </div>
    </section>
  );
}

