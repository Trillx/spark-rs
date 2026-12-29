// Run with `npm test` (Node's own test runner; it strips the types).
import assert from "node:assert/strict";
import { beforeEach, test } from "node:test";
import { LIST_MAX, LIST_MIN, READER_MIN, effectiveListWidth, loadListWidth, saveListWidth } from "./panes.ts";

const store = new Map<string, string>();
Object.assign(globalThis, {
  localStorage: {
    getItem: (key: string) => store.get(key) ?? null,
    setItem: (key: string, value: string) => store.set(key, value),
  },
});
beforeEach(() => store.clear());

test("the list's width is there the next time it's read", () => {
  assert.equal(loadListWidth(), LIST_MIN);
  saveListWidth(520);
  assert.equal(loadListWidth(), 520);
});

test("a saved width that makes no sense isn't used", () => {
  for (const [saved, width] of [
    ["wide", LIST_MIN],
    ["", LIST_MIN],
    ["10", LIST_MIN],
    ["99999", LIST_MAX],
  ] as const) {
    store.set("spark-rs:list-width", saved);
    assert.equal(loadListWidth(), width);
  }
});

test("a wide list gives way to the reader in a small window", () => {
  assert.equal(effectiveListWidth(LIST_MAX, 3000), LIST_MAX);
  assert.equal(effectiveListWidth(LIST_MAX, READER_MIN + 500), 500);
  assert.equal(effectiveListWidth(LIST_MAX, READER_MIN + 100), LIST_MIN);
});
