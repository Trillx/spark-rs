import assert from "node:assert/strict";
import { test } from "node:test";
import { fieldHistory, type FieldState } from "./fieldHistory.ts";

const at = (value: string, start = value.length, end = start): FieldState => ({ value, start, end });

/** Types into a history letter by letter, from `from`. */
function type(history: ReturnType<typeof fieldHistory>, from: string, text: string) {
  let value = from;
  for (const letter of text) history.changed(at(value), at((value += letter)), "insertText");
  return value;
}

test("what's typed in one go is one step, back and forward", () => {
  const h = fieldHistory();
  assert.equal(type(h, "Re: ", "hall"), "Re: hall");
  assert.deepEqual(h.step("undo", "Re: hall"), at("Re: "));
  assert.equal(h.step("undo", "Re: "), null);
  assert.deepEqual(h.step("redo", "Re: "), at("Re: hall"));
  assert.equal(h.step("redo", "Re: hall"), null);
});

test("moving the caret, deleting and pasting start new steps", () => {
  const h = fieldHistory();
  type(h, "", "abc");
  h.changed(at("abc", 0), at("xabc", 1), "insertText");
  h.changed(at("xabc", 1), at("abc", 0), "deleteContentBackward");
  h.changed(at("abc", 0, 3), at("pasted"), "insertFromPaste");
  assert.deepEqual(h.step("undo", "pasted"), at("abc", 0, 3));
  assert.deepEqual(h.step("undo", "abc"), at("xabc", 1));
  assert.deepEqual(h.step("undo", "xabc"), at("abc", 0));
  assert.deepEqual(h.step("undo", "abc"), at(""));
});

test("typing after an undo drops what could be redone", () => {
  const h = fieldHistory();
  type(h, "", "one");
  h.step("undo", "one");
  type(h, "", "two");
  assert.equal(h.step("redo", "two"), null);
  assert.deepEqual(h.step("undo", "two"), at(""));
});

test("a field the app changed starts over", () => {
  const h = fieldHistory();
  type(h, "", "ana@x.com,");
  // The address went to the list, and the field was emptied.
  assert.equal(h.step("undo", ""), null);
  assert.equal(h.step("redo", ""), null);
  type(h, "", "sam");
  assert.deepEqual(h.step("undo", "sam"), at(""));
  assert.equal(h.step("undo", ""), null);
});
