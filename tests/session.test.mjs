import test from "node:test";
import assert from "node:assert/strict";
import { initialPage, progressQueue, galleryUrl, browserKey, previewTokens } from "../src/lib/session.ts";

test("detail resumes, explicit preview page zero wins, first mode skips the database", async () => {
  const never = () => assert.fail("unexpected progress lookup");
  assert.equal(await initialPage(undefined, false, 60, async () => 49), 49);
  assert.equal(await initialPage(0, false, 60, never), 0);
  assert.equal(await initialPage(8, true, 60, never), 8);
  assert.equal(await initialPage(undefined, true, 60, never), 0);
  assert.equal(await initialPage(undefined, false, 60, async () => 60), 0);
  await assert.rejects(initialPage(undefined, false, 60, async () => { throw Error("offline"); }));
});

test("page writes are ordered even after a failure", async () => {
  const pages = [];
  const save = progressQueue(async (gid, page) => {
    if (page === 1) throw Error("busy");
    if (page === 2) await new Promise(resolve => setTimeout(resolve, 5));
    pages.push([gid, page]);
  });
  await Promise.all([assert.rejects(save(9, 1)), save(9, 2), save(9, 3)]);
  assert.deepEqual(pages, [[9, 2], [9, 3]]);
});

test("site URLs and list caches stay separate", () => {
  assert.equal(galleryUrl(0, 7, "demo"), "https://e-hentai.org/g/7/demo/");
  assert.equal(galleryUrl(1, 7, "demo"), "https://exhentai.org/g/7/demo/");
  assert.equal(new Set([0, 1].flatMap(site => [true, false].map(search => browserKey(site, search)))).size, 4);
});

test("a 40-item preview group and partial last group each load once", async () => {
  const calls = [];
  const token = previewTokens(async page => {
    calls.push(page);
    return Array.from({ length: page ? 2 : 40 }, (_, i) => ({
      index: page * 40 + i, pageUrl: "/s/1234567890/7-" + (page * 40 + i + 1),
    }));
  });
  assert.deepEqual(await Promise.all([39, 40, 41, 40].map(token)), Array(4).fill("1234567890"));
  assert.deepEqual(calls, [0, 1]);
});

test("a failed preview request can be retried", async () => {
  let tries = 0;
  const token = previewTokens(async () => ++tries === 1 ? [] : [{index: 0, pageUrl: "/s/abcdef0123/7-1"}]);
  await assert.rejects(token(0));
  assert.equal(await token(0), "abcdef0123");
});
