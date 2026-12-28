import { BlobCache } from "../src/lib/blobCache.ts";
import test from "node:test";
import assert from "node:assert/strict";
import { createActivity, retainFrame } from "../src/lib/activity.ts";

function mock() {
  const timers = new Set();
  const activity = createActivity(fn => {
    timers.add(fn);
    return () => timers.delete(fn);
  });
  return { activity, timers };
}

test("short minimize cancels cache trimming and repeated events are ignored", () => {
  const { activity, timers } = mock();
  let changes = 0;
  const off = activity.subscribe(() => changes++);
  activity.update(true);
  activity.update(true);
  assert.equal(timers.size, 1);
  assert.ok(activity.hidden() && !activity.idle());
  activity.update(false);
  assert.equal(timers.size, 0);
  assert.equal(changes, 2);
  off();
  activity.update(true);
  assert.equal(changes, 2);
});

test("extended tray hide trims once and foreground restores immediately", () => {
  const { activity, timers } = mock();
  const states = [];
  activity.subscribe(() => states.push([activity.hidden(), activity.idle()]));
  activity.update(true);
  for (const fn of timers) fn();
  activity.update(true);
  activity.update(false);
  assert.deepEqual(states, [[true,false],[true,true],[false,false]]);
});

test("keep the displayed frame or its pending-turn fallback", () => {
  const images = { 1: "one", 2: "two", 3: "three" };
  assert.deepEqual(retainFrame(images, 2, 1), { 2: "two" });
  assert.deepEqual(retainFrame(images, 4, 3), { 3: "three" });
  assert.deepEqual(retainFrame(images, 4), {});
  assert.equal(Object.keys(images).length, 3);
});

test("background trim keeps adjacent compressed pages and frees the byte budget", () => {
  const cache = new BlobCache(10, 7);
  for (let i=0; i<7; i++) cache.put(i, new Blob(["x"]));
  cache.retain(page => Math.abs(page - 3) <= 2);
  assert.equal(cache.get(0), undefined);
  assert.equal(cache.get(6), undefined);
  cache.put(8, new Blob(["xx"]));
  for (let i=1; i<=5; i++) assert.ok(cache.get(i));
});
