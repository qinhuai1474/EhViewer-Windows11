import type { RenameEntry } from "./api";

export const categories = ["全部", "识别", "未识别", "跳过", "命名冲突"] as const;

export function previewRow(e: RenameEntry, i: number) {
  const selectable = e.status === "renamed";
  const row = { e, i, selectable };
  if (!selectable) {
    return { ...row, category: "跳过", text: e.reason || (e.status === "failed" ? "失败" : "跳过") };
  }
  if (e.collision > 0) {
    return { ...row, category: "命名冲突", text: `命名冲突+${e.collision}` };
  }
  // The formatter reserves leading square brackets for author credits.
  return e.newName.startsWith("[")
    ? { ...row, category: "识别", text: "识别到作者" }
    : { ...row, category: "未识别", text: "未识别作者简单过滤" };
}
