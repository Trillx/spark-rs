import assert from "node:assert/strict";
import { beforeEach, test } from "node:test";
import { loadRowHeight, saveRowHeight } from "./rowHeight.ts";

const store = new Map<string, string>();
Object.defineProperty(globalThis, "localStorage", {
  value: { getItem: (k: string) => store.get(k) ?? null, setItem: (k: string, v: string) => void store.set(k, v) },
});
beforeEach(() => store.clear());

test("rows are comfortable until compact is chosen", () => {
  assert.equal(loadRowHeight(), "comfortable");
  saveRowHeight("compact");
  assert.equal(loadRowHeight(), "compact");
  saveRowHeight("comfortable");
  assert.equal(loadRowHeight(), "comfortable");
});

test("a height it doesn't know is comfortable", () => {
  store.set("spark-rs.rowHeight", "tiny");
  assert.equal(loadRowHeight(), "comfortable");
});
