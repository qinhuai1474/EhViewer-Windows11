type View = "gallery" | "downloads" | "detail" | "previews" | "settings" | "folders";

export function Skeleton({ view, count, covers }: { view: View; count?: number; covers?: boolean }) {
  const size = count ?? { gallery: 20, previews: 24, downloads: 9, settings: 4, folders: 6, detail: 1 }[view];
  const layout = { gallery: "ggrid", previews: "v-pv-grid", downloads: "dl-list",
    detail: "sk-detail", settings: "sk-settings", folders: "sk-folders" }[view];
  return <div className={layout + " skeleton"} role="status" aria-label="正在加载">
    {view === "detail" ? <>
      <div className="v-detail-top"><div className="v-detail-cover sk" />
      <div className="v-detail-meta"><div className="sk sk-title" />
        <div className="v-meta-list">
          {Array.from({ length: 8 }, (_, i) => <div key={i} className="sk sk-meta" />)}
        </div>
        <div className="sk sk-actions" />
      </div>
      </div>
      <div className="sk sk-short" /><div className="sk sk-meta" />
    </> : Array.from({ length: Math.min(size, 60) }, (_, i) => {
      switch (view) {
        case "gallery": return <div key={i} className="gcard">
          <div className="gcard-thumb sk" />
          <div className="gcard-body"><div className="sk sk-category" />
            <div className="sk" /><div className="sk sk-short" /><div className="sk sk-meta" />
          </div>
        </div>;
        case "previews": return <div key={i} className="v-pv-item sk" />;
        case "settings": return <div key={i} className="st-section">
          <div className="sk sk-short" /><div className="sk sk-field" /><div className="sk sk-field" />
        </div>;
        default: return <div key={i} className={view === "downloads" ? "dl-row" : "sk-folder"}>
          {covers && <div className="dl-thumb sk" />}
          <div className="sk sk-name" /><div className="sk sk-end" />
          {view === "downloads" && <div className="sk sk-controls" />}
        </div>;
      }
    })}
  </div>;
}
