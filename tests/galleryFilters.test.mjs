import test from "node:test";
import assert from "node:assert/strict";
import { DEFAULT_FILTERS, filterError, filteredCursor, OPTIONS } from "../src/lib/galleryFilters.ts";

test("advanced filter flags agree with the URL builder", () => {
  assert.deepEqual(OPTIONS.map(([, bit]) => bit), [16, 128, 256, 512, 1024]);
  assert.ok(filterError({ ...DEFAULT_FILTERS, category: 1023 }));
  assert.equal(filterError({ ...DEFAULT_FILTERS, category: 1019 }), "");
});

test("page limits allow one-sided queries and reject narrow ranges", () => {
  const check = (pageFrom, pageTo) => filterError({ ...DEFAULT_FILTERS, pageFrom, pageTo });
  for (const pair of [["", ""], ["1000", ""], ["", "10"], ["80", "100"], ["20", "40"]])
    assert.equal(check(...pair), "");
  for (const pair of [["-1", ""], ["0", ""], ["1.5", ""], ["1001", ""], ["", "9"],
    ["90", "70"], ["20", "39"], ["100", "120"], ["", "2147483648"]])
    assert.ok(check(...pair));
});

test("cursor preserves applied filters and server navigation without leaking across sites", () => {
  const base = "https://example.org/?f_cats=6&f_search=A%20%26%20B&f_sto=on&f_spf=30&page=2";
  const target = new URL(filteredCursor(base, "?next=42&f_cats=1"));
  assert.equal(target.searchParams.get("next"), "42");
  assert.deepEqual(target.searchParams.getAll("f_cats"), ["6"]);
  assert.equal(target.searchParams.get("f_search"), "A & B");
  assert.equal(target.searchParams.get("f_sto"), "on");
  assert.equal(target.searchParams.get("f_spf"), "30");
  assert.equal(target.searchParams.has("page"), false);
  assert.throws(() => filteredCursor(base, "https://other.example/?next=42"));
});
