import test from "node:test";
import assert from "node:assert/strict";
import { readFile } from "node:fs/promises";
import { build } from "vite";

test("release uses real IPC and excludes development fixture data", async () => {
  const bundle = await build({ logLevel: "silent", build: { write: false } });
  const chunks = [bundle].flat().flatMap(result => result.output);
  const js = chunks.filter(chunk => chunk.type === "chunk").map(chunk => chunk.code).join("");
  for (const token of ["ehMock", "fixture://", "示例画廊", "mock 环境", "ehimg://"]) {
    assert.equal(js.includes(token), false, token);
  }
  const rust = await readFile(new URL("../src-tauri/src/lib.rs", import.meta.url), "utf8");
  const handlers = rust.split("generate_handler![")[1].split("]")[0]
    .split(",").map(entry => entry.trim().split("::").at(-1)).filter(Boolean);
  assert.ok(handlers.length > 0);
  for (const name of handlers) {
    assert.ok(["'", '"', "`"].some(q => js.includes(q + name + q)), "unused IPC command " + name);
  }
  for (const removed of ["app_meta", "get_gallery_metadata", "resolve_showpage"]) {
    assert.ok(!handlers.includes(removed) && !js.includes(removed), removed);
  }
  for (const command of ["get_gallery_list", "fetch_image", "fetch_image_progress", "downloaded_page"]) {
    assert.ok(js.includes(command), command);
  }
});

test("CSP retains binary image URLs without the removed scheme", async () => {
  const config = JSON.parse(await readFile(new URL("../src-tauri/tauri.conf.json", import.meta.url), "utf8"));
  const images = config.app.security.csp.split(";").find(part => part.trim().startsWith("img-src"));
  assert.ok(images.includes("blob:"));
  assert.ok(!images.includes("ehimg:"));
});
