import type { RenameEntry } from "./api";

export const categories = ["全部", "识别", "未识别", "跳过", "命名冲突"] as const;

export function previewRow(e: RenameEntry, i: number) {
  const selectable = e.status === "renamed";
  const row = { e, i, selectable };
  if (!selectable) {
    return { ...row, category: "跳过", detail: e.reason || (e.status === "failed" ? "失败" : undefined) };
  }
  if (e.collision > 0) {
    return { ...row, category: "命名冲突", detail: `命名冲突+${e.collision}` };
  }
  // The formatter reserves leading square brackets for author credits.
  return e.newName.startsWith("[")
    ? { ...row, category: "识别", detail: undefined }
    : { ...row, category: "未识别", detail: "简单过滤" };
}
