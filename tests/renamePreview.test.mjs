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
  assert.equal(rows[3].text, "命名冲突+2");
  assert.equal(rows[2].text, "名称不变");
});
