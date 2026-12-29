import test from "node:test";
import assert from "node:assert/strict";
import { settingNumber } from "../src/lib/settingNumber.ts";

test("empty or invalid retry input preserves the setting, explicit zero disables it", () => {
  for (const text of ["", "  ", "NaN", "1e999"]) assert.equal(settingNumber(text, 5), 5);
  assert.equal(settingNumber("0", 5), 0);
});

test("integer limits for threads, retries and reader preload", () => {
  assert.equal(settingNumber("0", 5, 1, 10), 1);
  assert.equal(settingNumber("11", 5, 1, 10), 10);
  assert.equal(settingNumber("3.9", 5), 3);
  assert.equal(settingNumber("4294967296", 5), 4294967295);
  assert.equal(settingNumber("25", 5, 0, 20), 20);
});
