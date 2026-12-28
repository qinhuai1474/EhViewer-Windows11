import test from "node:test";
import assert from "node:assert/strict";
import { ReaderImages } from "../src/lib/readerImages.ts";

const wanted = () => true;
const blob = new Blob(["image"]);

function reader(t, decode = async () => {}) {
  const revoked = [];
  t.mock.method(URL, "revokeObjectURL", url => revoked.push(url));
  let n = 0;
  t.mock.method(URL, "createObjectURL", () => "blob:" + ++n);
  globalThis.Image = class { decode() { return decode(); } };
  t.after(() => { delete globalThis.Image; });
  return { images: new ReaderImages(), revoked };
}

test("prefetch retains bytes and only committed evictions release URLs", async t => {
  const { images, revoked } = reader(t);
  const frame = {};
  assert.ok(await images.publish(5, blob, true, wanted, assert.fail));
  assert.equal(images.compressed.get(5), blob);
  for (const i of [1, 2]) {
    assert.ok(await images.publish(i, blob, false, wanted, url => frame[i] = url));
  }
  images.commit({ 1: frame[1] });
  assert.deepEqual(revoked, []);
  images.commit({ 2: frame[2] });
  assert.deepEqual(revoked, [frame[1]]);
  assert.ok(images.begin(1));
  assert.ok(!images.begin(2));
  images.reset();
  images.reset();
  assert.deepEqual(revoked, [frame[1], frame[2]]);
});

test("background cancellation leaves the new session pending and rejects late frames", async t => {
  const gate = Promise.withResolvers();
  const { images, revoked } = reader(t, () => gate.promise);
  const old = images.generation;
  assert.ok(images.begin(3));
  const pending = images.publish(3, blob, false, wanted, assert.fail);
  images.cancel();
  assert.ok(images.begin(3));
  images.end(3, old);
  assert.ok(!images.begin(3));
  gate.resolve();
  assert.equal(await pending, false);
  assert.deepEqual(revoked, ["blob:1"]);
  assert.equal(images.compressed.get(3), blob);
});

test("late decode failure does not evict fresh bytes after retry", async t => {
  const gate = Promise.withResolvers();
  const { images, revoked } = reader(t, () => gate.promise);
  const old = images.publish(2, blob, false, wanted, assert.fail);
  images.reset();
  const fresh = new Blob(["new"]);
  await images.publish(2, fresh, true, wanted, assert.fail);
  gate.reject(new Error("bad image"));
  assert.equal(await old, false);
  assert.equal(images.compressed.get(2), fresh);
  assert.equal(revoked.length, 1);
});

test("corrupt cached page is discarded for online fallback", async t => {
  const { images, revoked } = reader(t, async () => { throw new Error("bad"); });
  assert.equal(await images.publish(1, blob, false, wanted, assert.fail), false);
  assert.equal(images.compressed.get(1), undefined);
  assert.equal(revoked.length, 1);
});
