import assert from "node:assert/strict";
import { test } from "node:test";
import { undoCommand } from "./shortcuts.ts";

const press = (key: string, mods: Partial<Record<"ctrlKey" | "metaKey" | "altKey" | "shiftKey", boolean>> = {}) =>
  undoCommand({ key, ctrlKey: true, metaKey: false, altKey: false, shiftKey: false, ...mods });

test("Ctrl+Z undoes; Ctrl+Shift+Z and Ctrl+Y redo", () => {
  assert.equal(press("z"), "undo");
  // Caps Lock.
  assert.equal(press("Z"), "undo");
  assert.equal(press("Z", { shiftKey: true }), "redo");
  assert.equal(press("y"), "redo");
});

test("other keys are left alone", () => {
  assert.equal(press("z", { ctrlKey: false }), null);
  assert.equal(press("z", { altKey: true }), null);
  assert.equal(press("z", { metaKey: true }), null);
  assert.equal(press("Y", { shiftKey: true }), null);
  assert.equal(press("a"), null);
});
