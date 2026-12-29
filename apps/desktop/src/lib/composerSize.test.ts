// Run with `npm test` (Node's own test runner; it strips the types).
import assert from "node:assert/strict";
import { beforeEach, test } from "node:test";
import { COMPOSER_MIN, dragComposer, loadComposerSize, resetComposer, saveComposerSize } from "./composerSize.ts";

const store = new Map<string, string>();
Object.assign(globalThis, {
  localStorage: {
    getItem: (key: string) => store.get(key) ?? null,
    setItem: (key: string, value: string) => store.set(key, value),
  },
});
beforeEach(() => store.clear());

const start = { width: 560, height: 540 };
const max = { width: 1200, height: 800 };

test("the size is there the next time it's read", () => {
  assert.deepEqual(loadComposerSize(), {});
  saveComposerSize({ width: 700, height: 650 });
  assert.deepEqual(loadComposerSize(), { width: 700, height: 650 });
});

test("a saved size that makes no sense is left out", () => {
  store.set("spark-rs:composer-size", "not json");
  assert.deepEqual(loadComposerSize(), {});
  store.set("spark-rs:composer-size", "null");
  assert.deepEqual(loadComposerSize(), {});
  store.set("spark-rs:composer-size", '{"width":"wide","height":10}');
  assert.deepEqual(loadComposerSize(), { height: COMPOSER_MIN.height });
});

test("dragging up and left makes it bigger", () => {
  assert.deepEqual(dragComposer({}, "corner", start, max, -100, -50), { width: 660, height: 590 });
  assert.deepEqual(dragComposer({}, "left", start, max, -100, -50), { width: 660 });
  assert.deepEqual(dragComposer({}, "top", start, max, -100, -50), { height: 590 });
});

test("it stops at the smallest size and at the window", () => {
  assert.deepEqual(dragComposer({}, "corner", start, max, 900, 900), COMPOSER_MIN);
  assert.deepEqual(dragComposer({}, "corner", start, max, -900, -900), max);
});

test("the side that isn't dragged keeps its saved size in a small window", () => {
  const small = { width: 600, height: 500 };
  assert.deepEqual(dragComposer({ width: 1000, height: 700 }, "top", small, small, 5, 60), { width: 1000, height: 440 });
});

test("a press that doesn't move changes nothing", () => {
  assert.deepEqual(dragComposer({ width: 1000 }, "corner", start, max, 0, 0), { width: 1000 });
});

test("double-clicking puts back the default of the side it's on", () => {
  saveComposerSize(resetComposer({ width: 700, height: 650 }, "left"));
  assert.deepEqual(loadComposerSize(), { height: 650 });
  saveComposerSize(resetComposer({ width: 700, height: 650 }, "top"));
  assert.deepEqual(loadComposerSize(), { width: 700 });
  assert.deepEqual(resetComposer({ width: 700, height: 650 }, "corner"), {});
});
