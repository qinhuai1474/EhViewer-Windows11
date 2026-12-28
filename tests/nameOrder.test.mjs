import test from "node:test";
import assert from "node:assert/strict";
import { byName } from "../src/lib/nameOrder.ts";

test("name order is natural and leaves recency and ID positions unchanged", () => {
  const recent = Object.freeze(["Book 10", "Zoo", "book 2", "Alice Smith"]);
  assert.deepEqual(byName(recent), ["Alice Smith", "book 2", "Book 10", "Zoo"]);
  assert.deepEqual(recent, ["Book 10", "Zoo", "book 2", "Alice Smith"]);
});

test("Chinese names use pinyin and equivalent names keep their spelling", () => {
  assert.deepEqual(byName(["张三", "李四", "陈五"]), ["陈五", "李四", "张三"]);
  assert.deepEqual(byName(["Beta", "beta", "Alpha"]), ["Alpha", "Beta", "beta"]);
  assert.deepEqual(byName([]), []);
});
