import test from "node:test";
import assert from "node:assert/strict";
import { previewRow, categories } from "../src/lib/renamePreview.ts";

test("preview categories are exclusive and preserve source positions", () => {
  const rows = [
    { status: "renamed", newName: "[A] Book" },
    { status: "renamed", newName: "Book" },
    { status: "skipped", reason: "名称不变" },
    { status: "renamed", newName: "[A] Book 2", collision: 2 },
  ].map(previewRow);
  assert.deepEqual(rows.map(r => r.category), categories.slice(1));
  assert.deepEqual(rows.filter(r => r.selectable).map(r => r.i), [0, 1, 3]);
  assert.equal(rows[3].detail, "命名冲突+2");
  assert.equal(rows[2].detail, "名称不变");
});

test("skipped and failed items retain their explanations without changing the filter label", () => {
  for (const status of ["skipped", "failed"]) {
    const row = previewRow({ status, reason: "无法重命名", collision: 1 }, 4);
    assert.equal(row.category, "跳过");
    assert.equal(row.detail, "无法重命名");
    assert.equal(row.selectable, false);
  }
});
