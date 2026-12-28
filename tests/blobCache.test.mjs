import test from "node:test";
import assert from "node:assert/strict";
import { acquireImage, BlobCache, inWindow } from "../src/lib/blobCache.ts";

const blob = size => new Blob([new Uint8Array(size)]);

test("count cap evicts the least recently used thumbnail", () => {
  const cache = new BlobCache(2, 100);
  cache.put(1, blob(5));
  cache.put(2, blob(5));
  assert.equal(cache.get(1).size, 5);
  cache.put(3, blob(5));
  assert.equal(cache.get(2), undefined);
  assert.ok(cache.get(1));
});

test("byte budget counts replacements and ignores oversized pages", () => {
  const cache = new BlobCache(10, 10);
  cache.put(1, blob(8));
  cache.put(1, blob(3));
  cache.put(2, blob(7));
  cache.put(3, blob(11));
  assert.equal(cache.get(3), undefined);
  assert.equal(cache.get(1).size, 3);
  cache.put(4, blob(4));
  assert.equal(cache.get(2), undefined);
  assert.ok(cache.get(1));
  cache.clear();
  assert.equal(cache.get(1), undefined);
  cache.put(5, blob(10));
  assert.ok(cache.get(5));
});

test("jump discards old work but retains nearby pages at zero preload", () => {
  assert.ok(inWindow(22, 0, 20));
  assert.ok(!inWindow(23, 0, 20));
  assert.ok(!inWindow(22, 70, 20));
  assert.ok(inWindow(68, 70, 0));
  assert.ok(inWindow(72, 70, 0));
  assert.ok(!inWindow(73, 70, 0));
});

test("sprite stays readable until the last tile releases it", async () => {
  const sprite = blob(9);
  const a = acquireImage(sprite);
  const b = acquireImage(sprite);
  assert.equal(a.src, b.src);
  a.release();
  a.release();
  assert.equal((await (await fetch(b.src)).blob()).size, 9);
  b.release();
  await assert.rejects(fetch(a.src));
  const next = acquireImage(sprite);
  assert.notEqual(next.src, a.src);
  next.release();
});
