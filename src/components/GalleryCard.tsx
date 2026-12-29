import { Modal } from "./Modal";
import { useSitePreferences } from "../lib/Site";
import { galleryUrl } from "../lib/session";
import { useState } from "react";
import type { GalleryItem } from "../types";
import { downloadDelete, downloadStart } from "../lib/api";
import { RemoteImg } from "./RemoteImg";
import "./gallery.css";

interface Props {
  item: GalleryItem;
  onClick: (item: GalleryItem) => void;
  /** True when this gallery is already in the download queue. */
  queued?: boolean;
  previouslyDownloaded?: boolean;
}

export function GalleryCard({ item, onClick, previouslyDownloaded, queued = false }: Props) {
  const { site, showJpn } = useSitePreferences();
  const cat = item.category || "unknown";
  // Quick-download feedback: idle | busy | done | error.
  const [dl, setDl] = useState<"idle" | "busy" | "done" | "error">("idle");
  const [deleteOpen, setDeleteOpen] = useState(false);
  const [erase, setErase] = useState(false);

  const runQuickDownload = () => {
    // Already queued: open the remove-from-queue confirm instead.
    if (queued) {
      setErase(false);
      setDeleteOpen(true);
      return;
    }
    // In flight / showing feedback: no-op.
    if (dl !== "idle") return;
    setDl("busy");
    const canonical = galleryUrl(site, item.gid, item.token);
    downloadStart(item.gid, item.token, item.title, "", item.artist || "", "", item.circle || "", item.pages, canonical, item.thumb || "")
      .then(() => {
        setDl("done");
        setTimeout(() => setDl("idle"), 1600);
      })
      .catch(() => {
        setDl("error");
        setTimeout(() => setDl("idle"), 1600);
      });
  };

  const quickDownload = (e: React.MouseEvent) => {
    e.stopPropagation();
    e.preventDefault();
    runQuickDownload();
  };

  const quickDownloadKey = (e: React.KeyboardEvent) => {
    if (e.key === "Enter" || e.key === " ") {
      e.preventDefault();
      e.stopPropagation();
      runQuickDownload();
    }
  };

  const downloaded = previouslyDownloaded && dl === "idle";
  const checked = queued || downloaded || dl === "done";
  const label = queued ? "点击移除下载"
    : downloaded ? "已下载，点击重新下载"
    : dl === "done" ? "已加入下载队列"
    : dl === "error" ? "加入下载失败"
    : dl === "busy" ? "正在加入下载队列" : "快捷下载";

  return (
    <>
      <button type="button" className={previouslyDownloaded ? "gcard gcard-marked" : "gcard"} onClick={() => onClick(item)}>
      <div className="gcard-thumb">
        {previouslyDownloaded && <span className="gcard-marker">已下载</span>}
        {item.thumb ? (
          <RemoteImg url={item.thumb} alt="" loading="lazy" />
        ) : (
          <div className="gcard-thumb-placeholder" />
        )}
        <span
          role="button"
          tabIndex={0}
          title={label}
          aria-label={label}
          className={checked ? "gcard-dl gcard-dl--checked" : dl === "error" ? "gcard-dl gcard-dl--error" : "gcard-dl"}
          onClick={quickDownload}
          onKeyDown={quickDownloadKey}
        >
          {checked ? (
            <svg
              width="18"
              height="18"
              viewBox="0 0 24 24"
              fill="none"
              stroke="currentColor"
              strokeWidth="3"
              strokeLinecap="round"
              strokeLinejoin="round"
              aria-hidden="true"
            >
              <path d="M5 13l4 4 10-10" />
            </svg>
          ) : dl === "error" ? (
            <strong aria-hidden="true">!</strong>
          ) : (
            <svg
              width="14"
              height="14"
              viewBox="0 0 24 24"
              fill="none"
              stroke="currentColor"
              strokeWidth="2"
              strokeLinecap="round"
              strokeLinejoin="round"
              aria-hidden="true"
            >
              <path d="M12 5v10m0 0 4-4m-4 4-4-4" />
              <path d="M5 19h14" />
            </svg>
          )}
        </span>
        <span className="gcard-pages">{item.pages} 页</span>
      </div>
      <div className="gcard-body">
        <span className={`gcard-cat cat-${cat}`}>{cat}</span>
        <h3 className="gcard-title">{(showJpn && item.titleJpn?.trim()) || item.title}</h3>
        <div className="gcard-meta">
          <span>{formatRating(item.rating)}</span>
          {item.uploader ? <span>· {item.uploader}</span> : null}
        </div>
        <div className="gcard-posted">{item.posted}</div>
      </div>
      </button>
      <DlConfirm
        open={deleteOpen}
        erase={erase}
        onErase={setErase}
        onConfirm={() =>
          downloadDelete(item.gid, erase)
            .then(() => setDeleteOpen(false))
            .catch(() => setDeleteOpen(false))
        }
        onClose={() => setDeleteOpen(false)}
      />
    </>
  );
}

function formatRating(r: number): string {
  if (r < 0) return "未评分";
  return "★ " + r.toFixed(2).replace(/0$/, "");
}

function DlConfirm({
  open,
  erase,
  onErase,
  onConfirm,
  onClose,
}: {
  open: boolean;
  erase: boolean;
  onErase: (v: boolean) => void;
  onConfirm: () => void;
  onClose: () => void;
}) {
  if (!open) return null;
  return (
    <Modal title="移除下载" className="dl-modal gdl-modal" onClose={onClose}>
      <div className="dl-modal-title">移除下载</div>
      <div className="dl-delete-footer">
        <label className="dl-delete-erase">
          <input type="checkbox" checked={erase} onChange={e => onErase(e.target.checked)} />
          同时删除已下载文件
        </label>
        <div className="dl-delete-actions">
          <button data-initial-focus onClick={onClose}>取消</button>
          <button className="danger" onClick={onConfirm}>{erase ? "删除记录和文件" : "移除记录"}</button>
        </div>
      </div>
    </Modal>
  );
}
