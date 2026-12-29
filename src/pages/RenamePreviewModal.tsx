import { Modal } from "../components/Modal";
import { useMemo, useState } from "react";
import type { RenameReport } from "../lib/api";
import { categories, previewRow } from "../lib/renamePreview";

export function RenamePreviewModal({
  report,
  busy,
  onConfirm,
  onClose,
}: {
  report: RenameReport;
  busy: boolean;
  onConfirm: (rows:number[]) => void;
  onClose: () => void;
}) {
  const [filter, setFilter] = useState("全部");
  const rows = useMemo(() => report.entries.map(previewRow), [report.entries]);
  const [selected, setSelected] = useState(() => new Set(rows.filter(r => r.selectable).map(r => r.i)));
  const visible = filter === "全部" ? rows : rows.filter(r => r.category === filter);
  const available = visible.filter(r => r.selectable).map(r => r.i);
  const allSelected = available.length > 0 && available.every(i => selected.has(i));
  const toggle = (ids: number[], remove: boolean) => {
    if (busy) return;
    setSelected(prev => {
      const next = new Set(prev);
      for (const id of ids) {
        if (remove) next.delete(id);
        else next.add(id);
      }
      return next;
    });
  };
  return (
    <Modal className="rn-modal" title="重命名预览" onClose={busy ? undefined : onClose}>
      <div className="rn-modal-title">
        <span tabIndex={-1} data-initial-focus>重命名预览</span>
        <select aria-label="筛选重命名预览" value={filter} onChange={e=>setFilter(e.target.value)}>
          {categories.map(label => <option key={label}>{label}</option>)}
        </select>
        <button disabled={busy || !available.length} onClick={() => toggle(available, allSelected)}>
          {allSelected ? "取消全选" : "全选"}
        </button>
      </div>
      <div className="rn-modal-scroll">
        <table className="rn-preview">
          <thead>
            <tr>
              <th>重命名前</th>
              <th>重命名后</th>
              <th>状态</th>
            </tr>
          </thead>
          <tbody>
            {visible.map(({ e, i, selectable, category, detail }) => (
              <tr key={`${e.gid}-${i}`}
                className={selectable ? "rn-choice" : undefined}
                aria-selected={selectable ? selected.has(i) : undefined}
                tabIndex={selectable && !busy ? 0 : undefined}
                onClick={selectable ? () => toggle([i], selected.has(i)) : undefined}
                onKeyDown={event => {
                  if (event.key === " " || event.key === "Enter") {
                    event.preventDefault();
                    if (selectable && !event.repeat) toggle([i], selected.has(i));
                  }
                }}>
                <td className={`rn-old${e.status === "skipped" ? " skip" : ""}`}>{e.oldName}</td>
                <td className="rn-new">{e.newName || "—"}</td>
                <td title={detail} className={`rn-status ${selectable && e.collision ? "collision" : e.status}`}>
                  {category}
                </td>
              </tr>
            ))}
            {visible.length === 0 && (
              <tr>
                <td colSpan={3} className="rn-empty">没有符合条件的画廊。</td>
              </tr>
            )}
          </tbody>
        </table>
      </div>
      <div className="rn-modal-actions">
        <span aria-live="polite">将重命名 {selected.size} 项</span>
        <button onClick={onClose} disabled={busy}>取消</button>
        <button className="danger" onClick={()=>onConfirm([...selected])} disabled={busy || !selected.size}>
          {busy ? "处理中…" : "确认重命名"}
        </button>
      </div>
    </Modal>
  );
}
