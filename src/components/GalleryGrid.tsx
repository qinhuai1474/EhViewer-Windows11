import { useEffect, useState } from "react";
import { invoke } from "@tauri-apps/api/core";
import type { GalleryItem } from "../types";
import { GalleryCard } from "./GalleryCard";

interface Props {
  items: GalleryItem[];
  onOpen: (item: GalleryItem) => void;
  /** Gallery gids already present in the download queue. */
  downloadedGids: ReadonlySet<number>;
}

export function GalleryGrid({ items, onOpen, downloadedGids }: Props) {
  const [hits, setHits] = useState(new Set<number>());
  const ids = items.map(i => i.gid).join(",");
  useEffect(() => {
    let alive = true;
    if (ids) invoke<number[]>("downloaded_history", { ids: ids.split(",").map(Number) })
      .then(rows => { if (alive) setHits(new Set(rows)); }).catch(() => {});
    return () => { alive = false; };
  }, [ids, downloadedGids]);
  return (
    <div className="ggrid">
      {items.map((item) => (
        <GalleryCard
          key={item.gid}
          item={item}
          onClick={onOpen}
          previouslyDownloaded={hits.has(item.gid)}
          queued={downloadedGids.has(item.gid)}
        />
      ))}
    </div>
  );
}
