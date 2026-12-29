import test from "node:test";
import assert from "node:assert/strict";
import { createServer } from "vite";

test("mock download changes reach lists, markers and listeners", async t => {
  const server = await createServer({
    configFile: false, server: { middlewareMode: true, hmr: false, watch: null },
    optimizeDeps: { noDiscovery: true },
  });
  t.after(() => server.close());
  Object.defineProperty(globalThis, "localStorage", { configurable: true, value: { getItem: () => "1" } });
  const api = await server.ssrLoadModule("/src/lib/api.ts");
  const item = (await api.downloadList()).find(i => i.complete > 0 && i.state !== "finished");
  let changes = 0;
  const off = await api.onDownloadChanged(() => changes++);
  await api.downloadStop(item.gid);
  await api.downloadRelabel(item.gid, "test");
  const updated = (await api.downloadList()).find(i => i.gid === item.gid);
  assert.equal(updated.state, "paused");
  assert.equal(updated.label, "test");
  assert.notEqual(item.label, "test");
  assert.ok(await api.hasLocalDownload(item.gid));
  off();
  await api.downloadDelete(item.gid);
  assert.equal(changes, 2);
  assert.equal(await api.hasLocalDownload(item.gid), false);
  assert.ok(!(await api.queuedGalleryIds()).includes(item.gid));
});
