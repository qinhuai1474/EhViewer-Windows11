import test from "node:test";
import assert from "node:assert/strict";
import { watchDownloads } from "../src/lib/watchDownloads.ts";

const tick = () => new Promise(resolve => setImmediate(resolve));

test("bulk changes trigger one follow-up query and late data is ignored after leaving", async () => {
  const calls = [], values = [];
  let change, unsubscribed = 0;
  const stop = watchDownloads(cb => {
    change = cb;
    return Promise.resolve(() => unsubscribed++);
  }, () => new Promise(resolve => calls.push(resolve)), value => values.push(value));
  for (let i = 0; i < 100; i++) change();
  assert.equal(calls.length, 1);
  calls[0](1);
  await tick();
  assert.equal(calls.length, 2);
  stop();
  calls[1](2);
  change();
  await tick();
  assert.deepEqual(values, [1]);
  assert.equal(unsubscribed, 1);
  assert.equal(calls.length, 2);
});

test("a failed query does not prevent the next update", async () => {
  let change, attempts = 0;
  const values = [];
  const stop = watchDownloads(cb => {
    change = cb;
    return Promise.resolve(() => {});
  }, async () => {
    if (++attempts === 1) throw Error("offline");
    return 42;
  }, value => values.push(value), err => values.push(err.message));
  await tick();
  await change();
  stop();
  assert.deepEqual(values, ["offline", 42]);
});
