// Run with `npm test` (Node's own test runner; it strips the types).
import assert from "node:assert/strict";
import { test } from "node:test";
import { undoHistory } from "./undoHistory.ts";

const step = (id: number, until = 1000) => ({ id, text: `step ${id}`, undo: () => {}, until });

test("changes are undone one at a time, the latest first", () => {
  const history = undoHistory();
  for (const id of [1, 2, 3]) history.add(step(id));
  for (const id of [3, 2, 1]) {
    assert.equal(history.newest(0)?.id, id);
    history.drop(id);
  }
  assert.equal(history.newest(0), undefined);
});

test("a change undone from its toast isn't undone again", () => {
  const history = undoHistory();
  history.add(step(1));
  history.add(step(2));
  history.drop(2);
  assert.equal(history.newest(0)?.id, 1);
});

test("what's final is passed over, for older changes that aren't", () => {
  const history = undoHistory();
  history.add(step(1, 1000));
  history.add(step(2, 100));
  assert.equal(history.newest(99)?.id, 2);
  assert.equal(history.newest(100)?.id, 1);
  assert.equal(history.newest(1000), undefined);
});

test("nothing is left once it's cleared", () => {
  const history = undoHistory();
  history.add(step(1));
  history.clear();
  assert.equal(history.newest(0), undefined);
});
