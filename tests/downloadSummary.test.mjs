import test from "node:test";
import assert from "node:assert/strict";
import { summarizeDownloads, deselect, finishBatch } from "../src/lib/downloadSummary.ts";

test("download counts preserve default label, active order and page errors", () => {
  const rows = ["finished", "downloading", "wait", "paused", "failed", "none", "downloading"]
    .map((state, gid) => ({ state, gid, label: ["", "默认", "a", "b", "b", "a", "a"][gid] }));
  rows[2].failures = [{ page: 5 }];
  rows[4].failures = [{ page: 3 }];
  const summary = summarizeDownloads(rows);
  assert.deepEqual(summary.stats, { total: 7, completed: 1, active: 2, waiting: 1, paused: 1, failed: 1 });
  assert.equal(summary.current, rows[1]);
  assert.deepEqual(summary.labels, ["a", "b", "默认"]);
  assert.deepEqual(summary.labels.map(label => summary.counts.get(label)), [3, 2, 2]);
  assert.deepEqual(summary.failures, [rows[2], rows[4]]);
});

test("empty queue clears current task and counts", () => {
  const summary = summarizeDownloads([]);
  assert.equal(summary.current, undefined);
  assert.equal(summary.stats.total, 0);
  assert.equal(summary.counts.size, 0);
  assert.deepEqual(summary.failures, []);
});

test("batch removal keeps unrelated selections and leaves the original intact", () => {
  const ids = Array.from({ length: 5000 }, (_, i) => i);
  const original = new Set([...ids, 9000]);
  assert.deepEqual([...deselect(original, ids)], [9000]);
  assert.equal(original.size, 5001);
});

test("a failed batch stays busy until the other operations settle", async () => {
  let finished = false;
  await assert.rejects(finishBatch([
    () => { throw new Error("failed"); },
    async () => { await new Promise(resolve => setImmediate(resolve)); finished = true; },
  ]), /failed/);
  assert.equal(finished, true);
});
